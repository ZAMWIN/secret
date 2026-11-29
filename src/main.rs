//! tg-rs entry point. The Iced shell is implemented in `crates/tg-ui`; this
//! binary is a thin wrapper so `cargo run` keeps working after the Slint
//! strangler is removed at S12.

fn main() {
    if let Err(error) = tg_ui::shell::run() {
        eprintln!("tg-rs: {error:?}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn entry_point_compiles() {
        // Compilation is the assertion for the thin wrapper.
    }
}
