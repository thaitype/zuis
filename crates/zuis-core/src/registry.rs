//! What the core needs from the outside to keep bots and profiles. The daemon
//! implements these on disk; tests implement them in memory.

use std::path::PathBuf;

use crate::binding::Binding;
use crate::error::CoreError;
use crate::name::{BotName, ProfileName};
use crate::profile::{Profile, ProfileInfo, ProfileSpec};
use crate::teams::Teams;

pub trait BotRegistry: Send + Sync {
    fn get(&self, bot: &BotName) -> Option<Binding>;
    /// All records, sorted by name.
    fn list(&self) -> Vec<Binding>;
    /// Adds or replaces a record. On error nothing changed.
    fn save(&self, binding: &Binding) -> Result<(), CoreError>;
    /// Also takes the bot out of its team, in the same step.
    fn remove(&self, bot: &BotName) -> Result<(), CoreError>;
    fn teams(&self) -> Teams;
    /// Stores the document if it `follows` what is held, with the revision
    /// raised, and returns what was stored.
    fn replace_teams(&self, teams: Teams) -> Result<Teams, CoreError>;
}

pub trait ProfileStore: Send + Sync {
    fn get(&self, name: &ProfileName) -> Option<Profile>;
    /// Every profile, sorted by name.
    fn list(&self) -> Vec<ProfileInfo>;
    /// Checks a profile the user wrote and keeps it. The name must be free.
    fn create(&self, name: &ProfileName, spec: ProfileSpec) -> Result<ProfileInfo, CoreError>;
    /// Removes a stored profile that no bot record names, looking and removing
    /// in one step.
    fn remove(&self, name: &ProfileName) -> Result<(), CoreError>;
}

pub trait HomeMaker: Send + Sync {
    /// Makes the home of a new bot and returns its path. `home` overrides the
    /// default place. An existing non-empty path is refused.
    fn create(
        &self,
        bot: &BotName,
        home: Option<PathBuf>,
        instruction_file: &str,
    ) -> Result<PathBuf, CoreError>;
}
