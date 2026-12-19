#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub removed: usize,
}

/// Makes text safe to type into a terminal. `\r\n` becomes `\n`; every other
/// control character except `\n` and `\t` is removed, because one of them can
/// end a paste early or interrupt the agent.
pub fn clean_text(text: &str) -> Cleaned {
    let mut removed = 0;
    let text = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| {
            let keep = !c.is_control() || c == '\n' || c == '\t';
            removed += usize::from(!keep);
            keep
        })
        .collect();
    Cleaned { text, removed }
}
