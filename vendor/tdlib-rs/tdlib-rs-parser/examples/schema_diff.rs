// Copyright 2024 - developers of the `tdlib-rs` project.
//
// Licensed under the Apache License, Version 2.0 <LICENSE-APACHE or
// https://www.apache.org/licenses/LICENSE-2.0> or the MIT license
// <LICENSE-MIT or https://opensource.org/licenses/MIT>, at your
// option. This file may not be copied, modified, or distributed
// except according to those terms.

//! Schema diff helper (lib-session-2, S6).
//!
//! Compares two `.tl` schemas and reports added and removed constructors
//! and functions. With a third argument — a text file with one name per
//! line — it also reports which **removals** are in that focus set, so a
//! schema bump (e.g. 1.8.61 → 1.8.71) can be checked against the names the
//! client compiles against (`docs/lib/COMPATIBILITY.md` code blocks).
//!
//! ```text
//! cargo run --example schema_diff -- tl/api_1.8.61.tl tl/api_1.8.71.tl
//! cargo run --example schema_diff -- tl/api_1.8.61.tl tl/api_1.8.71.tl focus.txt
//! ```
//!
//! Focus names are matched on a common form (lower case, separators
//! removed), so the Rust `get_me` in the pin matches the TL `getMe`.
//!
//! Exit code 1 means a focused name was removed (a breaking bump);
//! 0 means nothing the focus set needs disappeared. Parsing errors are
//! reported per definition and do not abort the comparison: TDLib's
//! schema starts with bare-type declarations (`double ? = Double;`) that
//! the parser does not implement, and they are skipped.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::process::ExitCode;

use tdlib_rs_parser::parse_tl_file;
use tdlib_rs_parser::tl::{Category, Definition};

/// Names of one schema, split by category.
#[derive(Default)]
struct Schema {
    types: BTreeSet<String>,
    functions: BTreeSet<String>,
}

impl Schema {
    fn read(path: &str) -> Result<Self, String> {
        let contents = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
        let mut schema = Self::default();
        for definition in parse_tl_file(contents) {
            match definition {
                Ok(Definition { name, category, .. }) => match category {
                    Category::Types => {
                        schema.types.insert(name);
                    }
                    Category::Functions => {
                        schema.functions.insert(name);
                    }
                },
                Err(error) => eprintln!("warning: skipping an unparseable definition: {error:?}"),
            }
        }
        Ok(schema)
    }
}

fn report(label: &str, old: &BTreeSet<String>, new: &BTreeSet<String>) {
    let added: Vec<&String> = new.difference(old).collect();
    let removed: Vec<&String> = old.difference(new).collect();
    println!("{label}: {} added, {} removed", added.len(), removed.len());
    for name in &added {
        println!("  + {name}");
    }
    for name in &removed {
        println!("  - {name}");
    }
}

/// Compare TL names with Rust names on a common form: lower case, no
/// separators. `getMe` (schema) and `get_me` (the client's pin) collapse
/// to the same key, and so do `messageText` and `MessageText`.
fn normalize(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn read_focus(path: &str) -> Result<BTreeSet<String>, String> {
    let contents = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    Ok(contents
        .split_whitespace()
        .map(normalize)
        .filter(|name| !name.is_empty())
        .collect())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let (Some(old_path), Some(new_path)) = (args.first(), args.get(1)) else {
        eprintln!("usage: schema_diff <old.tl> <new.tl> [focus.txt]");
        return ExitCode::from(2);
    };

    let old = match Schema::read(old_path) {
        Ok(schema) => schema,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let new = match Schema::read(new_path) {
        Ok(schema) => schema,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };

    report("constructors", &old.types, &new.types);
    report("functions", &old.functions, &new.functions);

    let Some(focus_path) = args.get(2) else {
        return ExitCode::SUCCESS;
    };
    let focus = match read_focus(focus_path) {
        Ok(focus) => focus,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(2);
        }
    };
    let removed: BTreeSet<&String> = old
        .types
        .difference(&new.types)
        .chain(old.functions.difference(&new.functions))
        .collect();
    let hits: Vec<&&String> = removed
        .iter()
        .filter(|name| focus.contains(&normalize(name)))
        .collect();
    if hits.is_empty() {
        println!("focus: no removed name is used by the focus set");
        return ExitCode::SUCCESS;
    }
    println!("focus: {} removed name(s) the focus set uses", hits.len());
    for name in hits {
        println!("  ! {name}");
    }
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::normalize;

    #[test]
    fn snake_case_and_camel_case_collapse() {
        assert_eq!(normalize("get_me"), normalize("getMe"));
        assert_eq!(normalize("MessageText"), normalize("messageText"));
        assert_eq!(normalize("`get_chat`"), "getchat");
        assert_eq!(normalize("---"), "");
    }
}
