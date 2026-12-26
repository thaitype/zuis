use std::path::PathBuf;
use std::sync::Arc;

use zuis_core::terminal::{
    AgentKind, BuiltinProfile, ConfigDirVar, Conversation, Launch, LaunchInput, ProfileRules,
    RefusedKey, SessionStore, quote,
};
use zuis_core::{CoreError, Key, guide};

use crate::files::{ClaudeSessions, SessionFiles};
use crate::sessions::Sessions;

/// Set for every start, over what a profile says. One Left key opens the agent
/// view and moves the conversation to the background, where stop and remove do
/// not reach it (measured on 2.1.353).
const FIXED_ENV: &[(&str, &str)] = &[("CLAUDE_CODE_DISABLE_AGENT_VIEW", "1")];

pub struct ClaudeCode {
    sessions: Sessions,
}

impl ClaudeCode {
    /// `logs` is where the hook logs of the bots are kept.
    pub fn new(logs: PathBuf) -> Self {
        Self::with_files(Arc::new(ClaudeSessions { logs }))
    }

    /// Over other files than the ones on disk.
    pub fn with_files(files: Arc<dyn SessionFiles>) -> Self {
        Self {
            sessions: Sessions::new(files),
        }
    }
}

/// Settings that make Claude Code append what it tells a `SessionStart` hook to
/// `log`, and that make the same hook give the agent `text` as context
/// (CLAUDE-1, CLI-4). Passed as JSON, so there is no settings file.
fn hook_settings(log: Option<&str>, text: &str) -> String {
    let context = serde_json::json!({
        "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": text }
    })
    .to_string();
    // The hook always reads its input, so Claude Code never waits on it.
    let record = match log {
        Some(log) => format!("{{ cat; echo; }} >> {}", quote(log)),
        None => "cat >/dev/null".to_owned(),
    };
    let command = format!("{record}; printf %s {}", quote(&context));
    let hook = serde_json::json!({ "type": "command", "command": command });
    serde_json::json!({ "hooks": { "SessionStart": [{ "hooks": [hook] }] } }).to_string()
}

impl AgentKind for ClaudeCode {
    fn name(&self) -> &'static str {
        "claude-code"
    }

    fn process(&self) -> &'static str {
        "claude"
    }

    fn engine_agent(&self) -> Option<&'static str> {
        Some("claude")
    }

    fn instruction_file(&self) -> &'static str {
        "CLAUDE.md"
    }

    fn config_dir(&self) -> Option<ConfigDirVar> {
        Some(ConfigDirVar {
            var: "CLAUDE_CONFIG_DIR",
            default: ".claude",
        })
    }

    fn profile_rules(&self) -> ProfileRules {
        ProfileRules {
            model_flag: Some("--model"),
            permission_flag: Some("--permission-mode"),
            // Listed by `claude --help` 2.1.353. Its behaviour is not measured.
            default_permission_mode: Some("manual"),
            // Claude Code keeps only the last one (measured on 2.1.353).
            reserved_flags: &["--settings"],
        }
    }

    fn builtin_profile(&self) -> Option<BuiltinProfile> {
        Some(BuiltinProfile {
            name: "claude",
            command: "claude",
            description: "Claude Code",
        })
    }

    fn launch(&self, input: &LaunchInput) -> Result<Launch, CoreError> {
        let profile = input.profile;
        let mut argv = profile.argv.clone();
        let rules = self.profile_rules();
        for (flag, value) in [
            (rules.model_flag, &profile.model),
            (rules.permission_flag, &profile.permission_mode),
        ] {
            if let (Some(flag), Some(value)) = (flag, value) {
                argv.extend([flag.to_owned(), value.clone()]);
            }
        }
        let session = match input.conversation {
            Conversation::New(id) => Some(("--session-id", id)),
            Conversation::Resume(id) => Some(("--resume", id)),
            Conversation::Continue => None,
        };
        if let Some((flag, id)) = session {
            argv.extend([flag.to_owned(), id.to_owned()]);
        }
        // CLAUDE-1, CLI-4.
        let log = self.sessions.files().log_path(input.label);
        argv.extend([
            "--settings".to_owned(),
            hook_settings(
                log.as_deref().and_then(|l| l.to_str()),
                &guide::start_text(input.bot),
            ),
        ]);
        let mut env = profile.env.clone();
        env.retain(|(key, _)| !FIXED_ENV.iter().any(|(fixed, _)| key == fixed));
        env.extend(FIXED_ENV.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
        Ok(Launch {
            argv,
            env,
            session: session.map(|(_, id)| id.to_owned()),
        })
    }

    fn exit_text(&self) -> Option<&'static str> {
        Some("/exit")
    }

    fn refused_keys(&self) -> &'static [RefusedKey] {
        // Ctrl+Z suspends Claude Code, and nothing typed later brings it back.
        &[RefusedKey {
            key: Key::Ctrl('z'),
            why: "Ctrl+Z would suspend claude-code",
        }]
    }

    fn sessions(&self) -> Option<&dyn SessionStore> {
        Some(&self.sessions)
    }
}

#[cfg(test)]
#[path = "../tests/unit/kind.rs"]
mod tests;
