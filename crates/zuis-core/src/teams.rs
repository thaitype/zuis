//! Named groups of bots, for the list of them. The whole document is read and
//! written at once.

use std::collections::HashSet;

use crate::error::{CoreError, ErrorCode};
use crate::name::BotName;

pub const MAX_TEAMS: usize = 200;
const MAX_ID: usize = 64;
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Teams {
    /// Goes up with every change. A write names the one it was made from.
    pub rev: u64,
    pub teams: Vec<Team>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    /// Made by whoever makes the team.
    pub id: String,
    pub name: String,
    pub members: Vec<BotName>,
}

impl Teams {
    /// Trims the names and checks what the document can tell by itself.
    pub fn checked(mut self) -> Result<Self, CoreError> {
        if self.teams.len() > MAX_TEAMS {
            return Err(invalid(format!("there can be {MAX_TEAMS} teams")));
        }
        let (mut ids, mut names, mut bots) = (HashSet::new(), HashSet::new(), HashSet::new());
        for team in &mut self.teams {
            team.name = team.name.trim().to_owned();
            let id = &team.id;
            if id.is_empty() || id.chars().count() > MAX_ID {
                return Err(invalid(format!("a team id has 1 to {MAX_ID} characters")));
            }
            if !ids.insert(id.clone()) {
                return Err(invalid(format!("two teams have the id {id:?}")));
            }
            if team.name.is_empty() || team.name.chars().count() > MAX_NAME {
                return Err(invalid(format!(
                    "a team name has 1 to {MAX_NAME} characters"
                )));
            }
            if !names.insert(team.name.to_lowercase()) {
                return Err(invalid(format!("two teams are named {:?}", team.name)));
            }
            if let Some(bot) = team
                .members
                .iter()
                .find(|bot| !bots.insert(bot.to_string()))
            {
                return Err(invalid(format!(
                    "{bot} is listed twice; a bot is in one team"
                )));
            }
        }
        Ok(self)
    }

    /// What a registry checks before it stores `self`, while it holds still the
    /// bots and the revision it has.
    pub fn follows(&self, rev: u64, exists: impl Fn(&BotName) -> bool) -> Result<(), CoreError> {
        if self.rev != rev {
            let message = "the teams were changed since they were read";
            return Err(CoreError::new(ErrorCode::StaleRev, message));
        }
        let mut members = self.teams.iter().flat_map(|team| &team.members);
        match members.find(|bot| !exists(bot)) {
            Some(bot) => Err(invalid(format!("there is no bot {bot}"))),
            None => Ok(()),
        }
    }

    /// Takes a bot out of its team. A change raises the revision.
    pub fn drop_member(&mut self, bot: &BotName) {
        let mut was = false;
        for team in &mut self.teams {
            let before = team.members.len();
            team.members.retain(|member| member != bot);
            was |= team.members.len() != before;
        }
        self.rev += u64::from(was);
    }
}

fn invalid(message: String) -> CoreError {
    CoreError::new(ErrorCode::InvalidRequest, message)
}
