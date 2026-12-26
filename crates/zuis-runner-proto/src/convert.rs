//! Each wire type and the type of `zuis-core` it stands for.

use std::path::{Path, PathBuf};

use time::format_description::well_known::Rfc3339;
use zuis_core::terminal::{
    BotLabel, EngineError, EngineKind, Found, SessionRef, SessionSpec, StateHint,
};
use zuis_core::{
    CoreError, Entry, ErrorCode, FileType, FilesError, Input, PaneSize, ScreenRequest, ScreenText,
    SessionSummary, Stat, Timestamp, ToolCall, Transcript, Turn, TurnRole, Usage, Window,
};

use crate::body::*;
use crate::error::{Code, ErrorBody};
use crate::key::{WireInput, WireKey};

impl EngineKindName {
    pub fn to_core(self) -> EngineKind {
        match self {
            Self::Herdr => EngineKind("herdr"),
            Self::Fake => EngineKind("fake"),
        }
    }

    /// `None` for an engine the wire has no name for.
    pub fn from_core(kind: EngineKind) -> Option<Self> {
        match kind.0 {
            "herdr" => Some(Self::Herdr),
            "fake" => Some(Self::Fake),
            _ => None,
        }
    }
}

impl From<StateHint> for WireHint {
    fn from(hint: StateHint) -> Self {
        match hint {
            StateHint::Idle => Self::Idle,
            StateHint::Working => Self::Working,
            StateHint::Blocked => Self::Blocked,
            StateHint::Unknown => Self::Unknown,
        }
    }
}

impl From<WireHint> for StateHint {
    fn from(hint: WireHint) -> Self {
        match hint {
            WireHint::Idle => Self::Idle,
            WireHint::Working => Self::Working,
            WireHint::Blocked => Self::Blocked,
            WireHint::Unknown => Self::Unknown,
        }
    }
}

impl From<&Found> for WireFound {
    fn from(found: &Found) -> Self {
        Self {
            session: found.session.0.clone(),
            foreground: found.foreground.clone(),
            agent: found.agent.clone(),
            hint: found.hint.into(),
        }
    }
}

impl From<WireFound> for Found {
    fn from(found: WireFound) -> Self {
        Self {
            session: SessionRef(found.session),
            foreground: found.foreground,
            agent: found.agent,
            hint: found.hint.into(),
        }
    }
}

impl From<&SessionSpec> for WireSpec {
    fn from(spec: &SessionSpec) -> Self {
        Self {
            label: spec.label.0.clone(),
            cwd: spec.cwd.to_string_lossy().into_owned(),
            env: spec.env.clone(),
            env_from_file: spec.env_from_file.clone(),
            argv: spec.argv.clone(),
        }
    }
}

impl From<WireSpec> for SessionSpec {
    fn from(spec: WireSpec) -> Self {
        Self {
            label: BotLabel(spec.label),
            cwd: PathBuf::from(spec.cwd),
            env: spec.env,
            env_from_file: spec.env_from_file,
            argv: spec.argv,
        }
    }
}

impl From<PaneSize> for WireSize {
    fn from(size: PaneSize) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
        }
    }
}

impl From<WireSize> for PaneSize {
    fn from(size: WireSize) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
        }
    }
}

impl From<ScreenRequest> for WireScreenRequest {
    fn from(request: ScreenRequest) -> Self {
        Self {
            lines: request.lines,
            visible: request.visible,
            ansi: request.ansi,
            size: request.size,
        }
    }
}

impl From<WireScreenRequest> for ScreenRequest {
    fn from(request: WireScreenRequest) -> Self {
        Self {
            lines: request.lines,
            visible: request.visible,
            ansi: request.ansi,
            size: request.size,
        }
    }
}

impl From<&ScreenText> for WireScreen {
    fn from(screen: &ScreenText) -> Self {
        Self {
            text: screen.text.clone(),
            size: screen.size.map(Into::into),
        }
    }
}

impl From<WireScreen> for ScreenText {
    fn from(screen: WireScreen) -> Self {
        Self {
            text: screen.text,
            size: screen.size.map(Into::into),
        }
    }
}

impl From<zuis_core::Key> for WireKey {
    fn from(key: zuis_core::Key) -> Self {
        use zuis_core::Key as K;
        match key {
            K::Enter => Self::Enter,
            K::Escape => Self::Escape,
            K::Tab => Self::Tab,
            K::BackTab => Self::BackTab,
            K::Up => Self::Up,
            K::Down => Self::Down,
            K::Left => Self::Left,
            K::Right => Self::Right,
            K::Backspace => Self::Backspace,
            K::Delete => Self::Delete,
            K::Home => Self::Home,
            K::End => Self::End,
            K::PageUp => Self::PageUp,
            K::PageDown => Self::PageDown,
            K::Insert => Self::Insert,
            K::F(n) => Self::F(n),
            K::Ctrl(c) => Self::Ctrl(c),
            K::Alt(c) => Self::Alt(c),
            K::AltEnter => Self::AltEnter,
            K::AltBackspace => Self::AltBackspace,
            K::AltUp => Self::AltUp,
            K::AltDown => Self::AltDown,
            K::AltLeft => Self::AltLeft,
            K::AltRight => Self::AltRight,
            K::Char(c) => Self::Char(c),
        }
    }
}

impl From<WireKey> for zuis_core::Key {
    fn from(key: WireKey) -> Self {
        use zuis_core::Key as K;
        match key {
            WireKey::Enter => K::Enter,
            WireKey::Escape => K::Escape,
            WireKey::Tab => K::Tab,
            WireKey::BackTab => K::BackTab,
            WireKey::Up => K::Up,
            WireKey::Down => K::Down,
            WireKey::Left => K::Left,
            WireKey::Right => K::Right,
            WireKey::Backspace => K::Backspace,
            WireKey::Delete => K::Delete,
            WireKey::Home => K::Home,
            WireKey::End => K::End,
            WireKey::PageUp => K::PageUp,
            WireKey::PageDown => K::PageDown,
            WireKey::Insert => K::Insert,
            WireKey::F(n) => K::F(n),
            WireKey::Ctrl(c) => K::Ctrl(c),
            WireKey::Alt(c) => K::Alt(c),
            WireKey::AltEnter => K::AltEnter,
            WireKey::AltBackspace => K::AltBackspace,
            WireKey::AltUp => K::AltUp,
            WireKey::AltDown => K::AltDown,
            WireKey::AltLeft => K::AltLeft,
            WireKey::AltRight => K::AltRight,
            WireKey::Char(c) => K::Char(c),
        }
    }
}

impl From<&Input> for WireInput {
    fn from(input: &Input) -> Self {
        match input {
            Input::Key(key) => Self::Key((*key).into()),
            Input::Text(text) => Self::Text(text.clone()),
        }
    }
}

impl From<WireInput> for Input {
    fn from(input: WireInput) -> Self {
        match input {
            WireInput::Key(key) => Self::Key(key.into()),
            WireInput::Text(text) => Self::Text(text),
        }
    }
}

impl From<FileType> for WireFileType {
    fn from(kind: FileType) -> Self {
        match kind {
            FileType::File => Self::File,
            FileType::Folder => Self::Folder,
            FileType::Link => Self::Link,
            FileType::Other => Self::Other,
        }
    }
}

impl From<WireFileType> for FileType {
    fn from(kind: WireFileType) -> Self {
        match kind {
            WireFileType::File => Self::File,
            WireFileType::Folder => Self::Folder,
            WireFileType::Link => Self::Link,
            WireFileType::Other => Self::Other,
        }
    }
}

impl From<Stat> for WireStat {
    fn from(stat: Stat) -> Self {
        Self {
            size: stat.size,
            modified: stat.modified.into(),
            kind: stat.kind.into(),
        }
    }
}

impl From<WireStat> for Stat {
    fn from(stat: WireStat) -> Self {
        Self {
            size: stat.size,
            modified: stat.modified.into(),
            kind: stat.kind.into(),
        }
    }
}

impl From<&Entry> for WireEntry {
    fn from(entry: &Entry) -> Self {
        Self {
            name: entry.name.clone(),
            stat: entry.stat.into(),
        }
    }
}

impl From<WireEntry> for Entry {
    fn from(entry: WireEntry) -> Self {
        Self {
            name: entry.name,
            stat: entry.stat.into(),
        }
    }
}

impl From<Window> for WireWindow {
    fn from(window: Window) -> Self {
        Self {
            limit: window.limit,
            offset: window.offset,
            since: window.since,
        }
    }
}

impl From<WireWindow> for Window {
    fn from(window: WireWindow) -> Self {
        Self {
            limit: window.limit,
            offset: window.offset,
            since: window.since,
        }
    }
}

impl From<TurnRole> for WireRole {
    fn from(role: TurnRole) -> Self {
        match role {
            TurnRole::Human => Self::Human,
            TurnRole::Agent => Self::Agent,
            TurnRole::Event => Self::Event,
            TurnRole::CompactSummary => Self::CompactSummary,
        }
    }
}

impl From<WireRole> for TurnRole {
    fn from(role: WireRole) -> Self {
        match role {
            WireRole::Human => Self::Human,
            WireRole::Agent => Self::Agent,
            WireRole::Event => Self::Event,
            WireRole::CompactSummary => Self::CompactSummary,
        }
    }
}

impl From<&Turn> for WireTurn {
    fn from(turn: &Turn) -> Self {
        Self {
            role: turn.role.into(),
            timestamp: turn.timestamp.clone(),
            text: turn.text.clone(),
            thinking: turn.thinking.clone(),
            tools: turn
                .tools
                .iter()
                .map(|t| WireTool {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    input: t.input.clone(),
                    is_task: t.is_task,
                    result: t.result.clone(),
                    is_error: t.is_error,
                })
                .collect(),
            usage: turn.usage.map(|u| WireUsage {
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                cache_creation_input_tokens: u.cache_creation_input_tokens,
                cache_read_input_tokens: u.cache_read_input_tokens,
            }),
            mid_work: turn.mid_work,
            origin: turn.origin.clone(),
            kind: turn.kind.clone(),
            tool_use_id: turn.tool_use_id.clone(),
        }
    }
}

impl From<WireTurn> for Turn {
    fn from(turn: WireTurn) -> Self {
        Self {
            role: turn.role.into(),
            timestamp: turn.timestamp,
            text: turn.text,
            thinking: turn.thinking,
            tools: turn
                .tools
                .into_iter()
                .map(|t| ToolCall {
                    id: t.id,
                    name: t.name,
                    input: t.input,
                    is_task: t.is_task,
                    result: t.result,
                    is_error: t.is_error,
                })
                .collect(),
            usage: turn.usage.map(|u| Usage {
                input_tokens: u.input_tokens,
                output_tokens: u.output_tokens,
                cache_creation_input_tokens: u.cache_creation_input_tokens,
                cache_read_input_tokens: u.cache_read_input_tokens,
            }),
            mid_work: turn.mid_work,
            origin: turn.origin,
            kind: turn.kind,
            tool_use_id: turn.tool_use_id,
        }
    }
}

impl From<&Transcript> for WireTranscript {
    fn from(t: &Transcript) -> Self {
        Self {
            session_id: t.session_id.clone(),
            turns: t.turns.iter().map(Into::into).collect(),
            total: t.total,
        }
    }
}

impl From<WireTranscript> for Transcript {
    fn from(t: WireTranscript) -> Self {
        Self {
            session_id: t.session_id,
            turns: t.turns.into_iter().map(Into::into).collect(),
            total: t.total,
        }
    }
}

impl From<&SessionSummary> for WireSession {
    fn from(s: &SessionSummary) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            last_activity: s
                .last_activity
                .format(&Rfc3339)
                .expect("a timestamp formats as RFC 3339"),
            is_active: s.is_active,
        }
    }
}

impl WireSession {
    pub fn into_core(self) -> Result<SessionSummary, CoreError> {
        let last_activity = Timestamp::parse(&self.last_activity, &Rfc3339).map_err(|e| {
            CoreError::new(
                ErrorCode::Internal,
                format!("a runner sent a bad time {:?}: {e}", self.last_activity),
            )
        })?;
        Ok(SessionSummary {
            id: self.id,
            name: self.name,
            last_activity,
            is_active: self.is_active,
        })
    }
}

impl From<&EngineError> for ErrorBody {
    fn from(error: &EngineError) -> Self {
        let (code, message) = match error {
            EngineError::Unavailable(m) => (Code::EngineUnavailable, m.clone()),
            EngineError::NoServer(m) => (Code::EngineNoServer, m.clone()),
            EngineError::NotFound => (Code::EngineNotFound, "pane not found".into()),
            EngineError::Rejected { message, .. } => (Code::EngineRejected, message.clone()),
            EngineError::Timeout => (Code::EngineTimeout, "no answer in time".into()),
            EngineError::Lost => (Code::EngineLost, "connection lost".into()),
        };
        let mut body = ErrorBody::new(code, message);
        if let EngineError::Rejected { code, .. } = error {
            body.engine_code = Some(code.clone());
        }
        body
    }
}

impl ErrorBody {
    /// The engine error this is. A code that is not an engine's is a runner the
    /// node cannot use now.
    pub fn into_engine_error(self) -> EngineError {
        match self.code {
            Code::EngineUnavailable => EngineError::Unavailable(self.message),
            Code::EngineNoServer => EngineError::NoServer(self.message),
            Code::EngineNotFound => EngineError::NotFound,
            Code::EngineRejected => EngineError::Rejected {
                code: self.engine_code.unwrap_or_default(),
                message: self.message,
            },
            Code::EngineTimeout => EngineError::Timeout,
            Code::EngineLost => EngineError::Lost,
            _ => EngineError::Unavailable(format!("runner: {}", self.message)),
        }
    }

    pub fn into_files_error(self) -> FilesError {
        match self.code {
            Code::FilesNotFound => FilesError::NotFound,
            Code::FilesDenied => FilesError::Denied(self.message),
            Code::FilesTooLarge => FilesError::TooLarge {
                asked: self.asked.unwrap_or(0),
                cap: self.cap.unwrap_or(0),
            },
            Code::FilesIo => FilesError::Io(self.message),
            _ => FilesError::Unavailable(self.message),
        }
    }

    pub fn into_core_error(self) -> CoreError {
        let code = match self.code {
            Code::TranscriptUnreadable => ErrorCode::TranscriptUnreadable,
            Code::EngineUnavailable | Code::EngineNoServer => ErrorCode::EngineUnavailable,
            _ => ErrorCode::Internal,
        };
        CoreError::new(code, self.message)
    }
}

impl From<&FilesError> for ErrorBody {
    fn from(error: &FilesError) -> Self {
        match error {
            FilesError::NotFound => ErrorBody::new(Code::FilesNotFound, "not found"),
            FilesError::Denied(m) => ErrorBody::new(Code::FilesDenied, m.clone()),
            FilesError::TooLarge { asked, cap } => {
                let mut body = ErrorBody::new(
                    Code::FilesTooLarge,
                    format!("{asked} bytes asked, at most {cap} at once"),
                );
                body.asked = Some(*asked);
                body.cap = Some(*cap);
                body
            }
            FilesError::Unavailable(m) => ErrorBody::new(Code::FilesUnavailable, m.clone()),
            FilesError::Io(m) => ErrorBody::new(Code::FilesIo, m.clone()),
        }
    }
}

impl From<&CoreError> for ErrorBody {
    fn from(error: &CoreError) -> Self {
        let code = match error.code {
            ErrorCode::TranscriptUnreadable => Code::TranscriptUnreadable,
            _ => Code::Internal,
        };
        ErrorBody::new(code, error.message.clone())
    }
}

/// A path as it crosses.
pub fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
