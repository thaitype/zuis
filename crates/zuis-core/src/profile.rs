use std::collections::BTreeMap;

use crate::name::ProfileName;

/// An open string such as `claude-code`. The shared layer does not read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindName(pub String);

/// Where a profile comes from. Only a stored one can be removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSource {
    Builtin,
    /// `config.toml`.
    Config,
    /// Made through zuisd and kept by it.
    Stored,
}

/// What a send to a bot that is busy does when it names no mode (@ref CORE-14).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WhileWorking {
    /// It waits, and goes when the bot is ready.
    #[default]
    Queue,
    /// It goes into the turn that runs.
    Steer,
}

impl WhileWorking {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Steer => "steer",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Queue, Self::Steer]
            .into_iter()
            .find(|mode| mode.as_str() == word)
    }
}

/// A profile as a user writes it, before it is checked.
#[derive(Debug, Clone, Default)]
pub struct ProfileSpec {
    pub kind: String,
    pub command: String,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// `queue` or `steer`; left out, it is `queue`.
    pub while_working: Option<String>,
}

/// What an edit writes over a stored profile. It replaces: an optional field
/// that is left out is emptied. Only the command is kept when it is left out,
/// since nothing shows it (@ref SERVER-11).
#[derive(Debug, Clone, Default)]
pub struct ProfileEdit {
    /// The kind cannot change; when named, it must be the profile's.
    pub kind: Option<String>,
    pub command: Option<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub while_working: Option<String>,
}

/// A checked profile. Made by [`crate::terminal::resolve_profile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: ProfileName,
    pub kind: KindName,
    /// As it was written, for a copy or an edit that keeps it. Never sent out.
    pub command: String,
    /// Leading `KEY=VALUE` words of the command.
    pub env: Vec<(String, String)>,
    /// The rest of the command.
    pub argv: Vec<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub while_working: WhileWorking,
    pub source: ProfileSource,
}

/// What may be shown about a profile. It has no command on purpose: commands
/// can hold account paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInfo {
    pub name: ProfileName,
    pub kind: KindName,
    pub description: Option<String>,
    pub model: Option<String>,
    /// The mode in effect, the kind's own when the profile names none. An edit
    /// replaces the profile, so a client has to be able to send it back.
    pub permission_mode: Option<String>,
    pub while_working: WhileWorking,
    pub source: ProfileSource,
}

#[derive(Debug, Clone, Default)]
pub struct ProfileSet(BTreeMap<ProfileName, Profile>);

impl ProfileSet {
    /// Adds a profile. One with the same name is replaced.
    pub fn insert(&mut self, profile: Profile) {
        self.0.insert(profile.name.clone(), profile);
    }

    pub fn get(&self, name: &ProfileName) -> Option<&Profile> {
        self.0.get(name)
    }

    pub fn list(&self) -> Vec<ProfileInfo> {
        self.0
            .values()
            .map(|p| ProfileInfo {
                name: p.name.clone(),
                kind: p.kind.clone(),
                description: p.description.clone(),
                model: p.model.clone(),
                permission_mode: p.permission_mode.clone(),
                while_working: p.while_working,
                source: p.source,
            })
            .collect()
    }
}
