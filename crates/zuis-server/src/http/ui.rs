//! The web UI, served on the same origin as the API, so the rules of the API
//! hold for it unchanged.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

include!(concat!(env!("OUT_DIR"), "/ui_files.rs"));

/// Where the UI's files come from.
#[derive(Debug, Clone, Default)]
pub enum Ui {
    /// The files that were built into this program, if any.
    #[default]
    BuiltIn,
    /// A directory, read on every request.
    Dir(PathBuf),
}

impl Ui {
    async fn read(&self, path: &str) -> Option<Cow<'static, [u8]>> {
        match self {
            Self::BuiltIn => FILES
                .iter()
                .find(|(name, _)| *name == path)
                .map(|(_, bytes)| Cow::Borrowed(*bytes)),
            Self::Dir(dir) => {
                // Only plain names: nothing that climbs out of the directory.
                let plain = Path::new(path)
                    .components()
                    .all(|c| matches!(c, Component::Normal(_)));
                if !plain {
                    return None;
                }
                tokio::fs::read(dir.join(path)).await.ok().map(Cow::Owned)
            }
        }
    }

    /// The answer to a GET of `path`. A path that names no file is a page of
    /// the UI, which picks what to show from the address.
    pub(super) async fn answer(&self, path: &str) -> Response {
        let path = path.trim_start_matches('/');
        // Files under assets/ carry a hash of their content in their name.
        let asset = path.starts_with("assets/");
        let (name, bytes) = match self.read(path).await {
            Some(bytes) => (path, bytes),
            None => match self.read("index.html").await {
                Some(bytes) if !asset => ("index.html", bytes),
                found => {
                    let why = if found.is_some() {
                        "no such file"
                    } else {
                        "the web UI is not part of this build"
                    };
                    return (StatusCode::NOT_FOUND, why).into_response();
                }
            },
        };
        let cache = if asset {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        (
            [
                (header::CONTENT_TYPE, content_type(name)),
                (header::CACHE_CONTROL, cache),
                // With no auth, a page that frames the UI could steer clicks
                // into it.
                (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )
            .into_response()
    }
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}
