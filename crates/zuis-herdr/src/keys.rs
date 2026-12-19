use zuis_core::Key;

/// Herdr's name for a key, as measured on 0.9.5: it refuses `C-d` and a bare
/// space.
pub(crate) fn herdr_name(key: Key) -> String {
    match key {
        Key::Enter => "Enter".into(),
        Key::Escape => "Escape".into(),
        Key::Tab => "Tab".into(),
        Key::BackTab => "shift+tab".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Backspace => "Backspace".into(),
        Key::CtrlC => "ctrl+c".into(),
        Key::CtrlD => "ctrl+d".into(),
        Key::Char(' ') => "Space".into(),
        Key::Char(c) => c.to_string(),
    }
}
