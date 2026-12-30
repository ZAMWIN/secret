//! Offline smoke for the Iced shell: build state and views without a window.

use tg_ui::shell;

#[test]
fn shell_views_build_without_panic() {
    let app = shell::new();
    let _login = shell::view(&app);
    assert!(matches!(app.state.login, tg_app::delta::LoginStep::Phone));
}

#[test]
fn window_settings_respect_the_minimum() {
    let app = shell::new();
    let settings = shell::window_settings(&app);
    assert!(settings.min_size.is_some());
    assert!(!settings.maximized);
}
