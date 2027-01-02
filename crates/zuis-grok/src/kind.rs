use std::path::Path;
use std::sync::Arc;
use zuis_core::terminal::{
    AgentKind, BuiltinProfile, ConfigDirVar, Conversation, Launch, LaunchInput, ProfileRules,
    Screen, SessionQuery, SessionStore, StateHint,
};
use zuis_core::{CoreError, Key, Observed, guide};
use zuis_core::{TrustFile, TrustFormat};

use crate::screen;
use crate::sessions::Sessions;

/// Set for every start, so that no suggestion sits in the composer.
const FIXED_ENV: &[(&str, &str)] = &[("GROK_PROMPT_SUGGESTIONS", "false")];

#[derive(Default)]
pub struct Grok {
    sessions: Sessions,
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

    fn trust_file(&self, config_dir: &Path, _: bool, _: &Path) -> Option<TrustFile> {
        Some(TrustFile {
            path: config_dir.join("trusted_folders.toml"),
            format: TrustFormat::Grok,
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
        // @ref CLI-4, @ref GROK-1.
        let argv = with_rules(argv, &guide::start_line(input.bot));
        let mut env = profile.env.clone();
        env.retain(|(key, _)| !FIXED_ENV.iter().any(|(fixed, _)| key == fixed));
        env.extend(FIXED_ENV.iter().map(|&(k, v)| (k.to_owned(), v.to_owned())));
        Ok(Launch {
            argv,
            env,
            session: session.map(|(_, id)| id.to_owned()),
        })
    }

    fn reads_screen(&self, _hint: StateHint) -> bool {
        true
    }

    fn screen_reason(&self, screen: &Screen) -> Option<Observed> {
        Some(screen::read(&screen.text()))
    }

    fn holds_draft(&self, screen: &Screen) -> bool {
        screen::holds_draft(&screen.text())
    }

    // @ref GROK-3.
    fn interrupt_clears_box(&self) -> bool {
        true
    }

    fn has_composer(&self, screen: &Screen) -> bool {
        screen::has_composer(&screen.text())
    }

    fn steer_file(&self) -> Option<&'static str> {
        Some("config.toml")
    }

    // Without the option Grok holds the text where zuis cannot see it (@ref GROK-3).
    fn steers(&self, file: &str) -> bool {
        let Ok(config) = file.parse::<toml::Table>() else {
            return false;
        };
        let ui = config.get("ui").and_then(|ui| ui.as_table());
        let follow_up = ui.and_then(|ui| ui.get("follow_up_behavior"));
        follow_up.and_then(|value| value.as_str()) == Some("steer")
    }

    fn exit_text(&self) -> Option<&'static str> {
        Some("/quit")
    }

    // Grok takes no notice of Escape during a turn.
    fn interrupt_key(&self) -> Key {
        Key::Ctrl('c')
    }

    fn sessions(&self) -> Option<Arc<dyn SessionStore>> {
        Some(Arc::new(self.sessions.clone()))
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

/// `argv` with one `--rules` that holds the rules of the profile, if it has any,
/// then `text`. Grok keeps only the last `--rules` it is given, so two would
/// lose the first. Of two in the profile, the last counts, as it does in Grok.
/// Both `--rules X` and `--rules=X` are read (@ref GROK-1).
pub(crate) fn with_rules(argv: Vec<String>, text: &str) -> Vec<String> {
    let mut kept = Vec::with_capacity(argv.len() + 2);
    let mut own: Option<String> = None;
    let mut words = argv.into_iter();
    while let Some(word) = words.next() {
        if word == "--rules" {
            // With no value, the word is left for Grok to refuse.
            match words.next() {
                Some(value) => own = Some(value),
                None => kept.push(word),
            }
        } else if let Some(value) = word.strip_prefix("--rules=") {
            own = Some(value.to_owned());
        } else {
            kept.push(word);
        }
    }
    let joined = match own {
        Some(own) if !own.is_empty() => format!("{own} {text}"),
        _ => text.to_owned(),
    };
    kept.extend(["--rules".to_owned(), joined]);
    kept
}
