//! The fields zuis reads from Herdr's answers.

use serde::Deserialize;
use zuis_core::PaneSize;

#[derive(Deserialize)]
pub(crate) struct PaneLayout {
    pub layout: Layout,
}

impl PaneLayout {
    pub(crate) fn size_of(&self, pane: &str) -> Option<PaneSize> {
        let found = self.layout.panes.iter().find(|p| p.pane_id == pane)?;
        Some(PaneSize {
            cols: found.rect.width,
            rows: found.rect.height,
        })
    }
}

#[derive(Deserialize)]
pub(crate) struct Layout {
    pub panes: Vec<LayoutPane>,
}

#[derive(Deserialize)]
pub(crate) struct LayoutPane {
    pub pane_id: String,
    pub rect: Rect,
}

#[derive(Deserialize)]
pub(crate) struct Rect {
    pub width: u16,
    pub height: u16,
}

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
    /// Names the terminal itself; a pane id can be used again.
    pub terminal_id: Option<String>,
    pub scroll: Option<Scroll>,
}

#[derive(Deserialize)]
pub(crate) struct Scroll {
    pub viewport_rows: u16,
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
