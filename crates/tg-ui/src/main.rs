//! Iced binary entry point. The shell uses in-process fixtures for the whole
//! phase A acceptance run; no real Telegram account is contacted.

fn main() -> iced::Result {
    tg_ui::shell::run()
}

#[cfg(test)]
mod tests {
    #[test]
    fn binary_target_compiles() {
        // Compilation is the assertion for the shell entry point.
    }
}
