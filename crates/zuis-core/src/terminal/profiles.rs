use std::path::Path;

use super::agent::ZUIS_BOT;
use super::cmdline::is_env_key;
use super::kind::KindTable;
use crate::name::ProfileName;
use crate::profile::{KindName, Profile, ProfileSet, ProfileSource, ProfileSpec, WhileWorking};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("profile {profile}: {reason}")]
pub struct ProfileError {
    pub profile: String,
    pub reason: String,
}

/// Checks a profile and splits its command (@ref CORE-8).
///
/// No shell runs the command, so nothing is expanded, except a leading `~/` in a
/// `KEY=VALUE` prefix: the value is quoted when typed and the shell would keep
/// the `~`.
pub fn resolve_profile(
    name: &ProfileName,
    spec: ProfileSpec,
    kinds: &KindTable,
    user_home: &Path,
) -> Result<Profile, ProfileError> {
    let fail = |reason: String| ProfileError {
        profile: name.to_string(),
        reason,
    };
    let kind = kinds
        .get(&spec.kind)
        .ok_or_else(|| fail(format!("unknown kind {:?}", spec.kind)))?;
    let rules = kind.profile_rules();

    let has_control = |s: &str| s.chars().any(char::is_control);
    if has_control(&spec.command)
        || spec.model.as_deref().is_some_and(has_control)
        || spec.permission_mode.as_deref().is_some_and(has_control)
    {
        return Err(fail("control character (such as a newline)".into()));
    }

    let words =
        shlex::split(&spec.command).ok_or_else(|| fail("unbalanced quote in command".into()))?;
    let mut env = Vec::new();
    let mut argv = Vec::new();
    for word in words {
        match word.split_once('=') {
            Some((key, value)) if argv.is_empty() && is_env_key(key) => {
                let value = match value.strip_prefix("~/") {
                    Some(rest) => user_home
                        .join(rest)
                        .to_str()
                        .ok_or_else(|| fail("home directory is not UTF-8".into()))?
                        .to_owned(),
                    None => value.to_owned(),
                };
                env.push((key.to_owned(), value));
            }
            _ => argv.push(word),
        }
    }
    if argv.is_empty() {
        return Err(fail("command has no program".into()));
    }

    // zuis sets it at every start, and the CLI trusts it to name the bot.
    let sets_bot = |key: &str| key == ZUIS_BOT;
    if env.iter().any(|(key, _)| sets_bot(key))
        || argv
            .iter()
            .any(|a| a.split_once('=').is_some_and(|(key, _)| sets_bot(key)))
    {
        return Err(fail(format!(
            "{ZUIS_BOT} is set by zuis; remove it from the command"
        )));
    }

    if let Some(var) = kind.config_dir().map(|c| c.var) {
        // zuis writes this variable itself, so it must know the value.
        if argv
            .iter()
            .any(|a| a.split_once('=').is_some_and(|(key, _)| key == var))
        {
            return Err(fail(format!(
                "set {var} before the program, not inside the command"
            )));
        }
    }

    let has_flag = |flag: &str| {
        argv.iter()
            .any(|a| a == flag || a.strip_prefix(flag).is_some_and(|r| r.starts_with('=')))
    };
    // A program may keep only the last one, and zuis's would replace the
    // profile's or be replaced by it.
    if let Some(flag) = rules.reserved_flags.iter().find(|flag| has_flag(flag)) {
        return Err(fail(format!(
            "zuis passes {flag} itself; put these settings in a settings file of the agent"
        )));
    }
    match rules.model_flag {
        Some(flag) if spec.model.is_some() && has_flag(flag) => {
            return Err(fail(format!("{flag} is both in command and set as model")));
        }
        None if spec.model.is_some() => {
            return Err(fail(format!("model is not supported for {}", spec.kind)));
        }
        _ => {}
    }
    match rules.permission_flag {
        Some(flag) if has_flag(flag) => {
            return Err(fail(format!("set permission_mode, not {flag} in command")));
        }
        None if spec.permission_mode.is_some() => {
            return Err(fail(format!(
                "permission_mode is not supported for {}",
                spec.kind
            )));
        }
        _ => {}
    }

    let while_working = match &spec.while_working {
        None => WhileWorking::default(),
        Some(word) => WhileWorking::parse(word)
            .ok_or_else(|| fail(format!("while_working is queue or steer, not {word:?}")))?,
    };

    Ok(Profile {
        name: name.clone(),
        permission_mode: spec
            .permission_mode
            .or_else(|| rules.default_permission_mode.map(str::to_owned)),
        kind: KindName(spec.kind),
        command: spec.command,
        env,
        argv,
        description: spec.description,
        model: spec.model,
        while_working,
        // Whoever keeps the profile says where it is from.
        source: ProfileSource::Config,
    })
}

/// The profiles that exist without a config file.
pub fn builtin_profiles(kinds: &KindTable) -> Result<ProfileSet, ProfileError> {
    let mut set = ProfileSet::default();
    for kind in kinds.iter() {
        let Some(builtin) = kind.builtin_profile() else {
            continue;
        };
        let spec = ProfileSpec {
            kind: kind.name().to_owned(),
            command: builtin.command.to_owned(),
            description: Some(builtin.description.to_owned()),
            ..ProfileSpec::default()
        };
        let name = ProfileName::new(builtin.name).map_err(|e| ProfileError {
            profile: builtin.name.to_owned(),
            reason: e.message,
        })?;
        let mut profile = resolve_profile(&name, spec, kinds, Path::new("/"))?;
        profile.source = ProfileSource::Builtin;
        set.insert(profile);
    }
    Ok(set)
}
