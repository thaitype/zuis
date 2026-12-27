use crate::error::{CoreError, ErrorCode};

/// One word of a shell command, so that none of it is read as syntax.
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

pub(crate) fn is_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Builds the one line that is typed into a shell to start an agent (@ref CORE-8).
/// Everything is quoted, so none of it is read as shell syntax. Control
/// characters are refused: a newline would run a second command and a tab would
/// start completion.
pub fn command_line(
    env: &[(String, String)],
    env_from_file: &[(String, String)],
    argv: &[String],
) -> Result<String, CoreError> {
    let refuse = |what: &str| Err(CoreError::new(ErrorCode::InvalidRequest, what.to_owned()));
    let mut words = Vec::new();
    for (key, value) in env {
        if !is_env_key(key) {
            return refuse("invalid environment variable name");
        }
        if value.chars().any(char::is_control) {
            return refuse("control character in the command");
        }
        words.push(format!("{key}={}", quote(value)));
    }
    for (key, path) in env_from_file {
        if !is_env_key(key) {
            return refuse("invalid environment variable name");
        }
        if !path.starts_with('/') || path.chars().any(char::is_control) {
            return refuse("a file for a variable must be an absolute path");
        }
        // The shell reads the file; its content is never in this line.
        words.push(format!("{key}=\"$(cat -- {})\"", quote(path)));
    }
    if argv.is_empty() {
        return refuse("empty command");
    }
    for arg in argv {
        if arg.chars().any(char::is_control) {
            return refuse("control character in the command");
        }
        words.push(quote(arg));
    }
    Ok(words.join(" "))
}
