//! Where zuisd is (@ref SERVER-11): `--url` or `ZUIS_URL`, then the file zuisd
//! wrote under `ZUIS_HOME`, then the default.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use zuis_api::Client;

use crate::token::{self, Env, Problem};

const DEFAULT: &str = "http://127.0.0.1:7420";
/// Far more than any address: a file that is larger is not ours.
const MAX_LEN: u64 = 1024;
pub(crate) const WAY_OUT: &str = "start zuisd again, or set ZUIS_URL or --url";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub url: String,
    /// The file it was read from, if it was.
    pub file: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unknown {
    /// Exit 2.
    Usage(String),
    /// There is a file and it does not say: exit 3. The default could be
    /// another zuisd, which must not be sent the secret of the client file.
    Broken(String),
}

/// `given` is `--url` or `ZUIS_URL`; with it nothing is read.
pub(crate) fn find(given: Option<String>, env: Env) -> Result<Address, Unknown> {
    let plain = |url: String| Address { url, file: None };
    if let Some(url) = given {
        return Ok(plain(url));
    }
    let client_file = match token::client_file(env) {
        Ok(file) => file,
        Err(Problem::Usage(message) | Problem::Refused(message)) => {
            return Err(Unknown::Usage(message));
        }
    };
    let Some(file) = client_file.map(|f| f.with_file_name("url")) else {
        return Ok(plain(DEFAULT.to_owned()));
    };
    match read(&file) {
        Ok(Some(url)) => Ok(Address {
            url,
            file: Some(file),
        }),
        Ok(None) => Ok(plain(DEFAULT.to_owned())),
        Err(why) => Err(Unknown::Broken(format!(
            "{} {why}: {WAY_OUT}",
            file.display()
        ))),
    }
}

/// `None` only when there is no file.
fn read(file: &Path) -> Result<Option<String>, String> {
    let unreadable = |e: io::Error| format!("cannot be read ({e})");
    let meta = match fs::metadata(file) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(unreadable(e)),
    };
    let not_one = || "does not hold the address of a zuisd".to_owned();
    // A pipe would make this wait.
    if !meta.is_file() || meta.len() > MAX_LEN {
        return Err(not_one());
    }
    let text = fs::read_to_string(file).map_err(unreadable)?;
    let url = text.strip_suffix('\n').unwrap_or(&text);
    let web = url.starts_with("http://") || url.starts_with("https://");
    if !web || url.contains(char::is_whitespace) || Client::new(url).is_err() {
        return Err(not_one());
    }
    Ok(Some(url.to_owned()))
}

#[cfg(test)]
#[path = "../tests/unit/address.rs"]
mod tests;
