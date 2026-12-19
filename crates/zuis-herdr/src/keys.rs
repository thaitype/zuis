use zuis_core::{Input, Key};

/// How a key or a text reaches Herdr.
pub(crate) enum Sent {
    /// A key name for `pane.send_keys`.
    Name(String),
    /// Bytes for `pane.send_text`, which types them unchanged.
    Text(String),
}

/// Herdr's way for one input, as measured on 0.9.5. It refuses `C-d` and a
/// bare space, and has no name for Delete, Home, End, Page Up, Page Down or
/// Insert: those go as the bytes xterm sends.
pub(crate) fn sent(input: &Input) -> Sent {
    let key = match input {
        Input::Text(text) => return Sent::Text(text.clone()),
        Input::Key(key) => *key,
    };
    Sent::Name(match key {
        Key::Delete => return Sent::Text("\x1b[3~".into()),
        Key::Home => return Sent::Text("\x1b[H".into()),
        Key::End => return Sent::Text("\x1b[F".into()),
        Key::PageUp => return Sent::Text("\x1b[5~".into()),
        Key::PageDown => return Sent::Text("\x1b[6~".into()),
        Key::Insert => return Sent::Text("\x1b[2~".into()),
        Key::Enter => "Enter".into(),
        Key::Escape => "Escape".into(),
        Key::Tab => "Tab".into(),
        Key::BackTab => "shift+tab".into(),
        Key::Up => "Up".into(),
        Key::Down => "Down".into(),
        Key::Left => "Left".into(),
        Key::Right => "Right".into(),
        Key::Backspace => "Backspace".into(),
        Key::F(n) => format!("F{n}"),
        Key::Ctrl(c) => format!("ctrl+{c}"),
        Key::Alt(' ') => "alt+Space".into(),
        Key::Alt(c) => format!("alt+{c}"),
        Key::AltEnter => "alt+Enter".into(),
        Key::AltBackspace => "alt+Backspace".into(),
        Key::AltUp => "alt+Up".into(),
        Key::AltDown => "alt+Down".into(),
        Key::AltLeft => "alt+Left".into(),
        Key::AltRight => "alt+Right".into(),
        Key::Char(' ') => "Space".into(),
        Key::Char(c) => c.to_string(),
    })
}
