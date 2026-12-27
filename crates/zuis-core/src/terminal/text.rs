#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleaned {
    pub text: String,
    pub removed: usize,
}

/// Makes text safe to type into a terminal (@ref CORE-4): a control character can end
/// a paste early or interrupt the agent.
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
