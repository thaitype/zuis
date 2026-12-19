use crate::key::Key;

/// The flags that pick a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionFlags {
    pub fresh: &'static str,
    pub resume: &'static str,
}

/// What differs between agent programs in a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KindSpec {
    pub kind: &'static str,
    pub expect_process: &'static str,
    pub instruction_file: &'static str,
    /// The agent name the engine reports. Without one, readiness is unknown.
    pub engine_agent: Option<&'static str>,
    pub session: Option<SessionFlags>,
    pub model_flag: Option<&'static str>,
    pub permission_flag: Option<&'static str>,
    /// Used when a profile sets no permission mode.
    pub default_permission_mode: Option<&'static str>,
    /// Where the agent keeps its settings and conversations.
    pub config_dir: Option<ConfigDirVar>,
    /// Takes settings as JSON, through which zuis asks to be told of every
    /// conversation the agent turns to. Its transcripts are Claude Code's.
    pub settings_flag: Option<&'static str>,
    /// Typed to ask the agent to exit.
    pub exit_text: Option<&'static str>,
    /// Set for every start, over what a profile says.
    pub fixed_env: &'static [(&'static str, &'static str)],
    /// Keys that would leave the bot unusable.
    pub refused_keys: &'static [Key],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigDirVar {
    /// The environment variable that moves it.
    pub var: &'static str,
    /// Where it is under the user's home without the variable.
    pub default: &'static str,
}

const CLAUDE_CODE: KindSpec = KindSpec {
    kind: "claude-code",
    expect_process: "claude",
    instruction_file: "CLAUDE.md",
    engine_agent: Some("claude"),
    session: Some(SessionFlags {
        fresh: "--session-id",
        resume: "--resume",
    }),
    model_flag: Some("--model"),
    permission_flag: Some("--permission-mode"),
    // Listed by `claude --help` 2.1.353. Its behaviour is not measured.
    default_permission_mode: Some("manual"),
    config_dir: Some(ConfigDirVar {
        var: "CLAUDE_CONFIG_DIR",
        default: ".claude",
    }),
    settings_flag: Some("--settings"),
    exit_text: Some("/exit"),
    // One Left key opens the agent view and moves the conversation to the
    // background, where stop and remove do not reach it (measured on 2.1.353).
    fixed_env: &[("CLAUDE_CODE_DISABLE_AGENT_VIEW", "1")],
    // Ctrl+Z suspends Claude Code, and nothing typed later brings it back.
    refused_keys: &[Key::Ctrl('z')],
};

/// Not measured with a real agent. A wrong process or agent name only makes
/// zuis refuse to write.
const CODEX: KindSpec = KindSpec {
    kind: "codex",
    expect_process: "codex",
    instruction_file: "AGENTS.md",
    engine_agent: Some("codex"),
    session: None,
    model_flag: None,
    permission_flag: None,
    default_permission_mode: None,
    config_dir: None,
    settings_flag: None,
    exit_text: None,
    fixed_env: &[],
    refused_keys: &[],
};

#[derive(Debug, Clone)]
pub struct KindTable(Vec<KindSpec>);

impl Default for KindTable {
    fn default() -> Self {
        Self(vec![CLAUDE_CODE, CODEX])
    }
}

impl KindTable {
    pub fn get(&self, kind: &str) -> Option<&KindSpec> {
        self.0.iter().find(|k| k.kind == kind)
    }

    /// The kind a stored bot came from, told by the process it expects.
    pub fn by_process(&self, process: &str) -> Option<&KindSpec> {
        self.0.iter().find(|k| k.expect_process == process)
    }

    /// Adds a kind, for tests that run a stand-in program.
    pub fn with(mut self, spec: KindSpec) -> Self {
        self.0.insert(0, spec);
        self
    }
}
