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

/// A checked profile. Made by [`crate::terminal::resolve_profile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: ProfileName,
    pub kind: KindName,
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
                while_working: p.while_working,
                source: p.source,
            })
            .collect()
    }
}
