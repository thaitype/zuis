//! The fields zuis reads from Herdr's answers.

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Pong {
    pub version: String,
}

#[derive(Deserialize)]
pub(crate) struct Pane {
    pub pane_id: String,
    pub label: Option<String>,
    pub agent: Option<String>,
    #[serde(default)]
    pub agent_status: String,
}

#[derive(Deserialize)]
pub(crate) struct PaneList {
    pub panes: Vec<Pane>,
}

#[derive(Deserialize)]
pub(crate) struct PaneInfo {
    pub pane: Pane,
}

#[derive(Deserialize)]
pub(crate) struct Process {
    pub name: String,
    #[allow(dead_code)] // used when starting
    pub cwd: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Processes {
    #[serde(default)]
    pub foreground_processes: Vec<Process>,
}

#[derive(Deserialize)]
pub(crate) struct ProcessInfo {
    pub process_info: Processes,
}

#[allow(dead_code)] // used when starting
#[derive(Deserialize)]
pub(crate) struct WorkspaceCreated {
    pub root_pane: Pane,
}

#[derive(Deserialize)]
pub(crate) struct Screen {
    pub text: String,
}

#[derive(Deserialize)]
pub(crate) struct PaneRead {
    pub read: Screen,
}
