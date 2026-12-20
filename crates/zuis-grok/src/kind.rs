use zuis_core::terminal::{
    AgentKind, BuiltinProfile, ConfigDirVar, Conversation, Launch, LaunchInput, ProfileRules,
    SessionQuery, SessionStore,
};
use zuis_core::{CoreError, Key, StatusReason};

use crate::screen;
use crate::sessions::Store;

/// Set for every start, so that no suggestion sits in the composer.
const FIXED_ENV: &[(&str, &str)] = &[("GROK_PROMPT_SUGGESTIONS", "false")];

#[derive(Default)]
pub struct Grok {
    sessions: Store,
}

impl Grok {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AgentKind for Grok {
    fn name(&self) -> &'static str {
        "grok"
    }

    fn process(&self) -> &'static str {
        "grok"
    }

    fn engine_agent(&self) -> Option<&'static str> {
        Some("grok")
    }

    fn instruction_file(&self) -> &'static str {
        "AGENTS.md"
    }

    fn config_dir(&self) -> Option<ConfigDirVar> {
        Some(ConfigDirVar {
            var: "GROK_HOME",
            default: ".grok",
        })
    }

    fn profile_rules(&self) -> ProfileRules {
        ProfileRules {
            model_flag: Some("-m"),
            permission_flag: Some("--permission-mode"),
            default_permission_mode: None,
            // They choose the conversation, which zuis does.
            reserved_flags: &[
                "-s",
                "--session-id",
                "-r",
                "--resume",
                "-c",
                "--continue",
                "--fork",
                "--fork-session",
            ],
        }
    }

    fn builtin_profile(&self) -> Option<BuiltinProfile> {
        Some(BuiltinProfile {
            name: "grok",
            command: "grok --minimal --no-memory",
            description: "Grok",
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
        // Never `-c`: it can open a conversation another pane has open.
        let session = match input.conversation {
            Conversation::New(id) => Some(("-s", id)),
            Conversation::Resume(id) => Some(("-r", id)),
            Conversation::Continue => None,
        };
        if let Some((flag, id)) = session {
            argv.extend([flag.to_owned(), id.to_owned()]);
        }
        let mut env = profile.env.clone();
        env.retain(|(key, _)| !FIXED_ENV.iter().any(|(fixed, _)| key == fixed));
        env.extend(FIXED_ENV.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
        Ok(Launch {
            argv,
            env,
            session: session.map(|(_, id)| id.to_owned()),
        })
    }

    fn reads_screen(&self) -> bool {
        true
    }

    fn screen_reason(&self, screen: &str) -> Option<StatusReason> {
        Some(screen::reason(screen))
    }

    fn exit_text(&self) -> Option<&'static str> {
        Some("/quit")
    }

    // Grok takes no notice of Escape during a turn.
    fn interrupt_key(&self) -> Key {
        Key::Ctrl('c')
    }

    fn sessions(&self) -> Option<&dyn SessionStore> {
        Some(&self.sessions)
    }

    fn session_query(&self) -> Option<&dyn SessionQuery> {
        Some(self)
    }
}

impl SessionQuery for Grok {
    fn command(&self) -> &'static str {
        "/session-info"
    }

    fn answer(&self, screen: &str) -> Option<String> {
        screen::session_id(screen)
    }

    fn starts_conversation(&self, message: &str) -> bool {
        matches!(message.split_whitespace().next(), Some("/new" | "/clear"))
    }
}
