//! What the core needs from the outside to keep bots. The daemon implements
//! these with files; tests implement them in memory.

use std::path::PathBuf;

use crate::binding::Binding;
use crate::error::CoreError;
use crate::name::BotName;

/// The stored records of all bots. Implementations are safe to share.
pub trait BotRegistry: Send + Sync {
    fn get(&self, bot: &BotName) -> Option<Binding>;
    /// All records, sorted by name.
    fn list(&self) -> Vec<Binding>;
    /// Adds or replaces a record. On error nothing changed.
    fn save(&self, binding: &Binding) -> Result<(), CoreError>;
    fn remove(&self, bot: &BotName) -> Result<(), CoreError>;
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
