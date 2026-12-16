// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Code to generate Rust's `struct`'s from TL definitions.
//!
//! Local patch (lib-session-1, L1 drift tolerance): fields whose TL
//! type is builtin (`bool`, the ints, `double`, `string`, `bytes`,
//! `vector<...>`) or optional ("may be null") get `#[serde(default)]`,
//! so a payload that omits such a field (schema drift) parses with
//! the zero value instead of failing. Enum/struct-typed fields stay
//! required: there is no honest default value for them, and a
//! mismatch there surfaces as `Err` (calls) or `Update::Unknown`
//! (the update stream) instead of a panic or invented data.

use crate::ignore_type;
use crate::metadata::Metadata;
use crate::rustifier;
use std::io::{self, Write};
use tdlib_rs_parser::tl::{Category, Definition};

/// Defines the `struct` corresponding to the definition:
///
/// ```ignore
/// pub struct Name {
///     pub field: Type,
/// }
/// ```
fn write_struct<W: Write>(
    file: &mut W,
    def: &Definition,
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    if rustifier::definitions::is_for_bots_only(def) && !gen_bots_only_api {
        return Ok(());
    }

    writeln!(file, "{}", rustifier::definitions::description(def, "    "))?;

    let serde_as = def
        .params
        .iter()
        .any(|p| rustifier::parameters::serde_as(p).is_some());

    if serde_as {
        writeln!(file, "    #[serde_as]",)?;
    }

    write!(file, "    #[derive(Clone, Debug, ",)?;
    if metadata.can_def_implement_default(def) {
        write!(file, "Default, ",)?;
    }
    writeln!(file, "PartialEq, Deserialize, Serialize)]",)?;

    writeln!(
        file,
        "    pub struct {} {{",
        rustifier::definitions::type_name(def),
    )?;

    for param in def.params.iter() {
        if rustifier::parameters::is_for_bots_only(param) && !gen_bots_only_api {
            continue;
        }

        writeln!(
            file,
            "{}",
            rustifier::parameters::description(param, "        ")
        )?;

        if let Some(serde_as) = rustifier::parameters::serde_as(param) {
            writeln!(file, "        #[serde_as(as = \"{serde_as}\")]")?;
        }
        if rustifier::parameters::is_builtin_type(param) {
            writeln!(file, "        #[serde(default)]")?;
        }
        write!(
            file,
            "        pub {}: ",
            rustifier::parameters::attr_name(param),
        )?;

        let is_optional = rustifier::parameters::is_optional(param);
        if is_optional {
            write!(file, "Option<")?;
        }
        write!(file, "{}", rustifier::parameters::qual_name(param))?;
        if is_optional {
            write!(file, ">")?;
        }

        writeln!(file, ",")?;
    }

    writeln!(file, "    }}")?;
    Ok(())
}

/// Writes an entire definition as Rust code (`struct`).
fn write_definition<W: Write>(
    file: &mut W,
    def: &Definition,
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    write_struct(file, def, metadata, gen_bots_only_api)?;
    Ok(())
}

/// Write the entire module dedicated to types.
pub(crate) fn write_types_mod<W: Write>(
    mut file: &mut W,
    definitions: &[Definition],
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    // Begin outermost mod
    writeln!(file, "#[allow(clippy::all)]")?;
    writeln!(file, "pub mod types {{")?;
    writeln!(file, "    use serde::{{Deserialize, Serialize}};")?;
    writeln!(file, "    use serde_with::{{serde_as, DisplayFromStr}};")?;

    let types = definitions
        .iter()
        .filter(|d| d.category == Category::Types && !ignore_type(&d.ty) && !d.params.is_empty());

    for definition in types {
        write_definition(&mut file, definition, metadata, gen_bots_only_api)?;
    }

    // End outermost mod
    writeln!(file, "}}")
}

#[cfg(test)]
mod tests {
    //! Emitter tests (lib-session-2, S5): pin the drift-tolerance rules
    //! that L1 introduced — builtin/optional fields default, enum-typed
    //! fields stay required — so a generator change cannot silently
    //! widen them.
    use super::write_types_mod;
    use crate::metadata::Metadata;
    use tdlib_rs_parser::{parse_tl_file, tl::Definition};

    fn generate(tl: &str, bots: bool) -> String {
        let definitions: Vec<Definition> =
            parse_tl_file(tl.to_owned()).map(Result::unwrap).collect();
        let metadata = Metadata::new(&definitions);
        let mut out = Vec::new();
        write_types_mod(&mut out, &definitions, &metadata, bots).unwrap();
        String::from_utf8(out).unwrap()
    }

    // Doc lines are `//@<field> <text>` in the real schema; capitalised
    // type names are unions, so they land in `crate::enums`.
    const THING: &str = "\
        //@description A thing\n\
        //@count Counter\n\
        //@name Name\n\
        //@kind Kind\n\
        //@extra Extra data; may be null\n\
        thing count:int32 name:string kind:ThingKind extra:ThingExtra = Thing;\n\
        //@description A plain kind\n\
        thingPlain = ThingKind;\n\
        //@description A fancy kind\n\
        thingFancy = ThingKind;\n";

    #[test]
    fn builtin_and_optional_fields_default_enum_fields_do_not() {
        let out = generate(THING, false);
        assert!(out.contains("pub struct Thing {"));
        assert!(out.contains("pub count: i32,"));
        assert!(out.contains("pub name: String,"));
        assert!(out.contains("pub kind: crate::enums::ThingKind,"));
        assert!(out.contains("pub extra: Option<crate::enums::ThingExtra>,"));
        assert_eq!(
            out.matches("#[serde(default)]").count(),
            3,
            "count, name, extra — not the enum-typed kind"
        );
        assert!(
            !out.contains("#[serde(default)]\n        pub kind:"),
            "an enum-typed field must stay required"
        );
    }

    #[test]
    fn bots_only_params_are_gated() {
        let tl = "\
            //@description A thing\n\
            //@secret Secret; for bots only\n\
            //@name Name\n\
            thing secret:string name:string = Thing;\n";
        assert!(!generate(tl, false).contains("pub secret: String,"));
        assert!(generate(tl, true).contains("pub secret: String,"));
    }

    #[test]
    fn an_empty_type_list_still_emits_the_module() {
        // Guards the module wrapper itself: the crate imports
        // `serde_with` from inside it, so the header must always exist.
        let out = generate("", false);
        assert!(out.contains("pub mod types {"));
        assert!(out.contains("use serde::{Deserialize, Serialize};"));
    }
}
