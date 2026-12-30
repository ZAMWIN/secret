//! Launch the Iced shell and report startup failures to stderr.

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
