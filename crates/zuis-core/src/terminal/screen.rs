//! A pane's visible screen, read once with its colour codes. A look takes both
//! the text and the styles from this one read (@ref CORE-15).

/// One row of the screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    text: String,
    /// For each character of `text`, whether it is drawn dim.
    dim: Vec<bool>,
}

impl Row {
    /// Without the codes and without trailing spaces.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether every character that is not a space, past the first `skip`
    /// characters, is drawn dim. `true` when there is none.
    pub fn dim_after(&self, skip: usize) -> bool {
        self.text
            .chars()
            .zip(&self.dim)
            .skip(skip)
            .all(|(c, dim)| c.is_whitespace() || *dim)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Screen {
    rows: Vec<Row>,
}

impl Screen {
    /// `ansi` is a visible screen as the engine gives it, with or without colour
    /// codes. Empty rows at the end are left out.
    pub fn parse(ansi: &str) -> Self {
        let mut dim = false;
        let mut rows = Vec::new();
        for line in ansi.split('\n') {
            let mut row = Row::default();
            let mut chars = line.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\u{1b}' => escape(&mut chars, &mut dim),
                    '\r' => {}
                    c => {
                        row.text.push(c);
                        row.dim.push(dim);
                    }
                }
            }
            // A no-break space is kept: it is how a kind tells its input box.
            let kept = row.text.trim_end_matches(' ').len();
            row.text.truncate(kept);
            row.dim.truncate(row.text.chars().count());
            rows.push(row);
        }
        while rows.last().is_some_and(|row| row.text.is_empty()) {
            rows.pop();
        }
        Self { rows }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The rows as plain text, one line each.
    pub fn text(&self) -> String {
        let rows: Vec<_> = self.rows.iter().map(Row::text).collect();
        rows.join("\n")
    }
}

/// Reads past one escape sequence, and keeps whether text is dim from then on.
fn escape(chars: &mut std::str::Chars<'_>, dim: &mut bool) {
    if chars.next() != Some('[') {
        return;
    }
    let mut parameters = String::new();
    for c in chars.by_ref() {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            if c == 'm' {
                style(&parameters, dim);
            }
            return;
        }
        parameters.push(c);
    }
}

/// The `2` that means dim is a parameter of its own: in `38;2;r;g;b` it says how
/// the colour is given.
fn style(parameters: &str, dim: &mut bool) {
    let mut values = parameters.split(';').map(|p| p.parse::<u16>().unwrap_or(0));
    while let Some(value) = values.next() {
        match value {
            38 | 48 | 58 => {
                let more = match values.next() {
                    Some(2) => 3,
                    Some(5) => 1,
                    _ => 0,
                };
                values.by_ref().take(more).for_each(drop);
            }
            0 | 22 => *dim = false,
            2 => *dim = true,
            _ => {}
        }
    }
}
