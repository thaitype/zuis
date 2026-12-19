use std::collections::BTreeMap;

use crate::name::ProfileName;

/// An open string such as `claude-code`. The shared layer does not read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentKind(pub String);

/// Where a profile comes from. Only a stored one can be removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSource {
    Builtin,
    /// `config.toml`.
    Config,
    /// Made through zuisd and kept by it.
    Stored,
}

/// A profile as a user writes it, before it is checked.
#[derive(Debug, Clone, Default)]
pub struct ProfileSpec {
    pub kind: String,
    pub command: String,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
}

/// A checked profile. Made by [`crate::terminal::resolve_profile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: ProfileName,
    pub kind: AgentKind,
    /// Leading `KEY=VALUE` words of the command.
    pub env: Vec<(String, String)>,
    /// The rest of the command.
    pub argv: Vec<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub source: ProfileSource,
}

/// What may be shown about a profile. It has no command on purpose: commands
/// can hold account paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInfo {
    pub name: ProfileName,
    pub kind: AgentKind,
    pub description: Option<String>,
    pub model: Option<String>,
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
                source: p.source,
            })
            .collect()
    }
}
