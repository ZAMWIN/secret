// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Code to generate Rust's `enum`'s from TL definitions.
//!
//! Local patch (lib-session-1, L1 drift tolerance): the `Update`
//! enum — the unsolicited tdjson stream — gains an
//! `Unknown(serde_json::Value)` catch-all variant, emitted with a
//! private `UpdateKnown` mirror enum and manual `Deserialize`/
//! `Serialize` impls, so an unknown `@type` (or a payload that no
//! longer matches its known variant) is preserved raw and
//! round-trips instead of failing the whole update. All other enums
//! keep the derived impls: their callers bind variants with
//! irrefutable patterns, so adding a variant there would be a
//! breaking API change (see docs/lib/DESIGN.md D-L1).

use crate::ignore_type;
use crate::metadata::Metadata;
use crate::rustifier;
use std::io::{self, Write};
use tdlib_rs_parser::tl::{Category, Definition, Type};

/// One enum variant to emit: name plus payload shape.
struct VariantInfo {
    variant: String,
    /// TL constructor name, used as the serde rename.
    rename: String,
    description: String,
    /// `crate::types::X` payload type; `None` for unit variants.
    payload: Option<String>,
    recursive: bool,
}

fn collect_variants(ty: &Type, metadata: &Metadata, gen_bots_only_api: bool) -> Vec<VariantInfo> {
    metadata
        .defs_with_type(ty)
        .iter()
        .filter(|d| !(rustifier::definitions::is_for_bots_only(d) && !gen_bots_only_api))
        .map(|d| VariantInfo {
            variant: rustifier::definitions::variant_name(d),
            rename: d.name.clone(),
            description: rustifier::definitions::description(d, "        "),
            payload: (!d.params.is_empty()).then(|| rustifier::definitions::qual_name(d)),
            recursive: metadata.is_recursive_def(d),
        })
        .collect()
}

fn write_variants<W: Write>(
    file: &mut W,
    variants: &[VariantInfo],
    with_rename_attrs: bool,
) -> io::Result<()> {
    for v in variants {
        writeln!(file, "{}", v.description)?;
        if with_rename_attrs {
            writeln!(
                file,
                "        #[serde(rename(serialize = \"{0}\", deserialize = \"{0}\"))]",
                v.rename
            )?;
        }
        match &v.payload {
            // Variant with no struct since it has no data and it only adds noise.
            None => writeln!(file, "        {},", v.variant)?,
            Some(payload) if v.recursive => {
                writeln!(file, "        {}(Box<{}>),", v.variant, payload)?
            }
            Some(payload) => writeln!(file, "        {}({}),", v.variant, payload)?,
        }
    }
    Ok(())
}

/// The `Update` enum name, special-cased for the raw catch-all.
const CATCH_ALL_ENUM: &str = "Update";

/// Writes an enumeration listing all types such as the following rust code:
///
/// ```ignore
/// pub enum Name {
///     Variant(crate::types::Name),
/// }
/// ```
fn write_enum<W: Write>(
    file: &mut W,
    ty: &Type,
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    let enum_name = rustifier::types::type_name(ty);
    let variants = collect_variants(ty, metadata, gen_bots_only_api);

    if enum_name != CATCH_ALL_ENUM {
        writeln!(
            file,
            "    #[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]",
        )?;
        writeln!(file, "    #[serde(tag = \"@type\")]")?;
        writeln!(file, "    pub enum {} {{", enum_name)?;
        write_variants(file, &variants, true)?;
        writeln!(file, "    }}")?;
        return Ok(());
    }

    // `Update`: public enum with the catch-all, a private known-only
    // mirror, and manual serde impls shuttling between the two.
    writeln!(file, "    #[derive(Clone, Debug, PartialEq)]")?;
    writeln!(file, "    pub enum Update {{")?;
    // Manual impls below shuttle through UpdateKnown, which carries
    // the rename attributes; the public variants need none (and
    // `#[serde(...)]` is invalid without a derive on this enum).
    write_variants(file, &variants, false)?;
    writeln!(
        file,
        "        /// Unknown update `@type` (or a payload that no longer \
         matches its known variant), preserved verbatim for drift \
         tolerance; serializes back to the original JSON value."
    )?;
    writeln!(file, "        Unknown(serde_json::Value),")?;
    writeln!(file, "    }}")?;

    writeln!(
        file,
        "    #[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]"
    )?;
    writeln!(file, "    #[serde(tag = \"@type\")]")?;
    writeln!(file, "    enum UpdateKnown {{")?;
    write_variants(file, &variants, true)?;
    writeln!(file, "    }}")?;

    writeln!(file, "    impl<'de> serde::Deserialize<'de> for Update {{")?;
    writeln!(
        file,
        "        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>"
    )?;
    writeln!(file, "        where")?;
    writeln!(file, "            D: serde::Deserializer<'de>,")?;
    writeln!(file, "        {{")?;
    writeln!(
        file,
        "            let value = serde_json::Value::deserialize(deserializer)?;"
    )?;
    writeln!(
        file,
        "            Ok(match serde_json::from_value::<UpdateKnown>(value.clone()) {{"
    )?;
    writeln!(file, "                Ok(known) => match known {{")?;
    for v in &variants {
        match &v.payload {
            None => writeln!(
                file,
                "                    UpdateKnown::{} => Self::{},",
                v.variant, v.variant
            )?,
            Some(_) => writeln!(
                file,
                "                    UpdateKnown::{}(payload) => Self::{}(payload),",
                v.variant, v.variant
            )?,
        }
    }
    writeln!(file, "                }},")?;
    writeln!(file, "                Err(_) => Self::Unknown(value),")?;
    writeln!(file, "            }})")?;
    writeln!(file, "        }}")?;
    writeln!(file, "    }}")?;

    // Serialize via a helper that builds the known-only mirror value.
    // Building it inline in each match arm (a ~150-arm match whose
    // temporaries stay alive across the nested `serialize` call)
    // blows the default thread stack in debug builds; the helper's
    // frame is released before serialization starts.
    writeln!(file, "    impl Update {{")?;
    writeln!(file, "        fn to_known(&self) -> Option<UpdateKnown> {{")?;
    writeln!(file, "            match self {{")?;
    writeln!(file, "                Self::Unknown(_) => None,")?;
    for v in &variants {
        match &v.payload {
            None => writeln!(
                file,
                "                Self::{} => Some(UpdateKnown::{}),",
                v.variant, v.variant
            )?,
            Some(_) => writeln!(
                file,
                "                Self::{}(payload) => Some(UpdateKnown::{}(payload.clone())),",
                v.variant, v.variant
            )?,
        }
    }
    writeln!(file, "            }}")?;
    writeln!(file, "        }}")?;
    writeln!(file, "    }}")?;

    writeln!(file, "    impl serde::Serialize for Update {{")?;
    writeln!(
        file,
        "        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>"
    )?;
    writeln!(file, "        where")?;
    writeln!(file, "            S: serde::Serializer,")?;
    writeln!(file, "        {{")?;
    writeln!(
        file,
        "            // `to_known` returns None only for `Unknown` (handled above)."
    )?;
    writeln!(file, "            match self.to_known() {{")?;
    writeln!(
        file,
        "                None => match self {{ Self::Unknown(value) => value.serialize(serializer), _ => unreachable!() }},"
    )?;
    writeln!(
        file,
        "                Some(known) => known.serialize(serializer),"
    )?;
    writeln!(file, "            }}")?;
    writeln!(file, "        }}")?;
    writeln!(file, "    }}")?;
    Ok(())
}

/// Write the entire module dedicated to enums.
pub(crate) fn write_enums_mod<W: Write>(
    mut file: &mut W,
    definitions: &[Definition],
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    // Begin outermost mod
    writeln!(file, "#[allow(clippy::all)]")?;
    writeln!(file, "pub mod enums {{")?;
    writeln!(file, "    use serde::{{Deserialize, Serialize}};")?;

    let mut enums: Vec<&Type> = definitions
        .iter()
        .filter(|d| d.category == Category::Types && !ignore_type(&d.ty))
        .map(|d| &d.ty)
        .collect();
    enums.dedup();

    for ty in enums {
        write_enum(&mut file, ty, metadata, gen_bots_only_api)?;
    }

    // End outermost mod
    writeln!(file, "}}")
}

#[cfg(test)]
mod tests {
    //! Emitter tests (lib-session-2, S5): the generated text is the
    //! contract the crate compiles against, so the invariants that
    //! matter on a schema bump are pinned here.
    use super::write_enums_mod;
    use crate::metadata::Metadata;
    use tdlib_rs_parser::{parse_tl_file, tl::Definition};

    fn generate(tl: &str, bots: bool) -> String {
        let definitions: Vec<Definition> =
            parse_tl_file(tl.to_owned()).map(Result::unwrap).collect();
        let metadata = Metadata::new(&definitions);
        let mut out = Vec::new();
        write_enums_mod(&mut out, &definitions, &metadata, bots).unwrap();
        String::from_utf8(out).unwrap()
    }

    const TWO_UPDATES: &str = "\
        //@description A thing changed\n\
        updateFoo value:int32 = Update;\n\
        //@description Another thing changed\n\
        updateBar = Update;\n\
        //@description A text message\n\
        messageText text:string = MessageContent;\n\
        //@description A photo message\n\
        messagePhoto photo:string = MessageContent;\n";

    #[test]
    fn only_update_gets_the_raw_catch_all() {
        let out = generate(TWO_UPDATES, false);
        // The catch-all is a variant; `serde_json::Value` also appears in
        // the hand-written `Deserialize` impl, so count the variant.
        assert_eq!(
            out.matches("Unknown(serde_json::Value),").count(),
            1,
            "exactly one catch-all, and it belongs to Update"
        );
        assert!(out.contains("pub enum Update {"));
        assert!(out.contains("enum UpdateKnown {"));
        assert!(out.contains("impl<'de> serde::Deserialize<'de> for Update {"));
        assert!(out.contains("impl serde::Serialize for Update {"));
        assert!(out.contains("Self::Unknown(value) => value.serialize(serializer)"));
    }

    #[test]
    fn other_enums_keep_derived_serde_impls() {
        let out = generate(TWO_UPDATES, false);
        let content = out
            .split("pub enum MessageContent {")
            .nth(1)
            .expect("MessageContent enum");
        assert!(!content.contains("Unknown"), "no catch-all outside Update");
        // The derive and the tag sit immediately above the declaration.
        assert!(out.contains(
            "    #[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]\n    #[serde(tag = \"@type\")]\n    pub enum MessageContent {"
        ));
    }

    #[test]
    fn bots_only_constructors_are_gated() {
        let tl = "\
            //@description A bot-only update; for bots only\n\
            updateBotThing = Update;\n\
            //@description A normal update\n\
            updateCommonThing value:int32 = Update;\n";
        let without_bots = generate(tl, false);
        let with_bots = generate(tl, true);
        // The bare variant name, not the `updateBotThing` rename string.
        assert!(!without_bots.contains("        BotThing,"));
        assert!(with_bots.contains("        BotThing,"));
        assert!(without_bots.contains("CommonThing(crate::types::UpdateCommonThing)"));
    }
}
