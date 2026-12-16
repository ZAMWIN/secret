// Copyright 2020 - developers of the `grammers` project.
// Copyright 2021 - developers of the `tdlib-rs` project.
// Copyright 2024 - developers of the `tgt` and `tdlib-rs` projects.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Code to generate Rust's `fn`'s from TL definitions.
//!
//! Local patch (lib-session-1, L2 fallible codegen): generated
//! functions map decode failures to a typed `types::Error`
//! (`code: -1`, function name + position only — never the payload)
//! instead of `unwrap()`-panicking on schema drift.

use crate::metadata::Metadata;
use crate::rustifier;
use std::io::{self, Write};
use tdlib_rs_parser::tl::{Category, Definition};

/// Defines the `function` corresponding to the definition:
///
/// ```ignore
/// pub async fn name(client_id: i32, field: Type) -> Result {
///
/// }
/// ```
fn write_function<W: Write>(
    file: &mut W,
    def: &Definition,
    _metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    if rustifier::definitions::is_for_bots_only(def) && !gen_bots_only_api {
        return Ok(());
    }

    // Documentation
    writeln!(file, "{}", rustifier::definitions::description(def, "    "))?;
    writeln!(file, "    /// # Arguments")?;
    for param in def.params.iter() {
        if rustifier::parameters::is_for_bots_only(param) && !gen_bots_only_api {
            continue;
        }

        writeln!(
            file,
            "    /// * `{}` - {}",
            rustifier::parameters::attr_name(param),
            param.description.replace('\n', "\n    /// ")
        )?;
    }
    writeln!(
        file,
        "    /// * `client_id` - The client id to send the request to"
    )?;

    // Function
    writeln!(file, "    #[allow(clippy::too_many_arguments)]")?;
    write!(
        file,
        "    pub async fn {}(",
        rustifier::definitions::function_name(def)
    )?;
    for param in def.params.iter() {
        if rustifier::parameters::is_for_bots_only(param) && !gen_bots_only_api {
            continue;
        }

        write!(file, "{}: ", rustifier::parameters::attr_name(param))?;

        let is_optional = rustifier::parameters::is_optional(param);
        if is_optional {
            write!(file, "Option<")?;
        }
        write!(file, "{}", rustifier::parameters::qual_name(param))?;
        if is_optional {
            write!(file, ">")?;
        }

        write!(file, ", ")?;
    }

    writeln!(
        file,
        "client_id: i32) -> Result<{}, crate::types::Error> {{",
        rustifier::types::qual_name(&def.ty, false)
    )?;

    // Compose request
    writeln!(file, "        let request = json!({{")?;
    writeln!(file, "            \"@type\": \"{}\",", def.name)?;
    for param in def.params.iter() {
        if rustifier::parameters::is_for_bots_only(param) && !gen_bots_only_api {
            continue;
        }

        writeln!(
            file,
            "            \"{0}\": {1},",
            param.name,
            rustifier::parameters::attr_name(param),
        )?;
    }
    writeln!(file, "        }});")?;

    // Send request
    let fn_name = rustifier::definitions::function_name(def);
    writeln!(
        file,
        "        let response = send_request(client_id, request).await;"
    )?;
    writeln!(file, "        if response[\"@type\"] == \"error\" {{")?;
    writeln!(
        file,
        "            return Err(serde_json::from_value(response).unwrap_or_else(|error| crate::types::Error {{ code: -1, message: format!(\"decode failure in {fn_name} at line {{}} column {{}}\", error.line(), error.column()) }}))"
    )?;
    writeln!(file, "        }}")?;

    if rustifier::types::is_ok(&def.ty) {
        writeln!(file, "        Ok(())")?;
    } else {
        writeln!(
            file,
            "        serde_json::from_value(response).map_err(|error| crate::types::Error {{ code: -1, message: format!(\"decode failure in {fn_name} at line {{}} column {{}}\", error.line(), error.column()) }})"
        )?;
    }

    writeln!(file, "    }}")?;
    Ok(())
}

/// Writes an entire definition as Rust code (`fn`).
fn write_definition<W: Write>(
    file: &mut W,
    def: &Definition,
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    write_function(file, def, metadata, gen_bots_only_api)?;
    Ok(())
}

/// Write the entire module dedicated to functions.
pub(crate) fn write_functions_mod<W: Write>(
    mut file: &mut W,
    definitions: &[Definition],
    metadata: &Metadata,
    gen_bots_only_api: bool,
) -> io::Result<()> {
    // Begin outermost mod
    writeln!(file, "#[allow(clippy::all)]")?;
    writeln!(file, "pub mod functions {{")?;
    writeln!(file, "    use serde_json::json;")?;
    writeln!(file, "    use crate::send_request;")?;

    let functions = definitions
        .iter()
        .filter(|d| d.category == Category::Functions);

    for definition in functions {
        write_definition(&mut file, definition, metadata, gen_bots_only_api)?;
    }

    // End outermost mod
    writeln!(file, "}}")
}

#[cfg(test)]
mod tests {
    //! Emitter tests (lib-session-2, S5): the generated functions are the
    //! client's whole request path, so pin that they stay async, tag the
    //! request correctly, and map failures to typed errors without an
    //! `unwrap`.
    use super::write_functions_mod;
    use crate::metadata::Metadata;
    use tdlib_rs_parser::{parse_tl_file, tl::Definition};

    fn generate(tl: &str, bots: bool) -> String {
        let definitions: Vec<Definition> =
            parse_tl_file(tl.to_owned()).map(Result::unwrap).collect();
        let metadata = Metadata::new(&definitions);
        let mut out = Vec::new();
        write_functions_mod(&mut out, &definitions, &metadata, bots).unwrap();
        String::from_utf8(out).unwrap()
    }

    const TWO_FUNCTIONS: &str = "\
        //@description A thing\n\
        //@name Name\n\
        thing name:string = Thing;\n\
        ---functions---\n\
        //@description Gets a thing\n\
        //@name Name\n\
        //@returns Thing\n\
        getThing name:string = Thing;\n\
        //@description Does it\n\
        //@returns Ok\n\
        doIt = Ok;\n";

    #[test]
    fn functions_are_async_and_tag_the_request() {
        let out = generate(TWO_FUNCTIONS, false);
        // A capitalised result type is a union, so it resolves to
        // `crate::enums` (same shape as the real `getMe = User`).
        assert!(out.contains(
            "pub async fn get_thing(name: String, client_id: i32) -> Result<crate::enums::Thing, crate::types::Error> {"
        ));
        assert!(out.contains("\"@type\": \"getThing\","));
        assert!(out.contains("let response = send_request(client_id, request).await;"));
        assert!(out.contains("if response[\"@type\"] == \"error\" {"));
    }

    #[test]
    fn decode_failures_are_typed_errors_not_unwraps() {
        let out = generate(TWO_FUNCTIONS, false);
        assert!(out.contains("code: -1"));
        assert!(out.contains("decode failure in get_thing at line"));
        assert!(
            !out.contains("from_value(response).unwrap()"),
            "no unwrap in generated request paths"
        );
        assert!(
            !out.contains("panic!"),
            "no panic in generated request paths"
        );
    }

    #[test]
    fn ok_results_become_unit() {
        let out = generate(TWO_FUNCTIONS, false);
        assert!(
            out.contains("pub async fn do_it(client_id: i32) -> Result<(), crate::types::Error> {")
        );
    }

    #[test]
    fn bots_only_functions_are_gated() {
        let tl = "\
            ---functions---\n\
            //@description A bot-only call; for bots only\n\
            botCall = Ok;\n\
            //@description A normal call\n\
            commonCall = Ok;\n";
        assert!(!generate(tl, false).contains("bot_call"));
        assert!(generate(tl, true).contains("bot_call"));
        assert!(generate(tl, false).contains("common_call"));
    }
}
