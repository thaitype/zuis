//! A fake Docker Engine API on a unix socket. It keeps every request it gets and answers
//! from a small model of images, volumes and containers.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::UnixListener;

#[derive(Debug, Clone)]
pub struct Rec {
    pub method: String,
    pub path: String,
    pub query: BTreeMap<String, String>,
    pub body: Value,
}

#[derive(Debug, Clone)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub spec: Value,
    pub running: bool,
    /// The id of the image when the container was made.
    pub image_id: String,
}

#[derive(Default)]
pub struct Model {
    pub log: Vec<Rec>,
    pub version: Option<Value>,
    pub info: Value,
    /// image name -> (id, user)
    pub images: BTreeMap<String, (String, String)>,
    pub volumes: BTreeMap<String, BTreeMap<String, String>>,
    pub containers: Vec<Container>,
    /// "METHOD /path-suffix" -> status, to make a route fail.
    pub fail: BTreeMap<String, u16>,
    /// A route that never answers.
    pub hang: Option<String>,
    /// Lists answer with everything, as a Docker that ignores the filters would.
    pub ignore_filters: bool,
    /// Program names `command -v` does not find in the fake container.
    pub missing: Vec<String>,
    /// image id -> (path -> content): what a container made from the image has to read.
    pub image_files: BTreeMap<String, BTreeMap<String, String>>,
    execs: BTreeMap<String, i64>,
    next: u32,
}

pub struct FakeDocker {
    pub socket: PathBuf,
    pub model: Arc<Mutex<Model>>,
    _dir: tempfile::TempDir,
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn label_match(labels: &BTreeMap<String, String>, filters: &Value) -> bool {
    filters["label"].as_array().is_none_or(|want| {
        want.iter()
            .filter_map(Value::as_str)
            .all(|w| match w.split_once('=') {
                Some((k, v)) => labels.get(k).is_some_and(|x| x == v),
                None => labels.contains_key(w),
            })
    })
}

fn labels_of(spec: &Value) -> BTreeMap<String, String> {
    spec["Labels"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

fn reply(status: u16, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

/// The tar that the archive API answers for one file: a header, the content, and the end.
pub fn tar_of(path: &str, content: &str) -> Vec<u8> {
    let mut header = [0u8; 512];
    let name = path.rsplit('/').next().unwrap_or(path).as_bytes();
    header[..name.len()].copy_from_slice(name);
    header[100..107].copy_from_slice(b"0000644");
    let size = format!("{:011o}", content.len());
    header[124..135].copy_from_slice(size.as_bytes());
    header[156] = b'0';
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut out = header.to_vec();
    out.extend_from_slice(content.as_bytes());
    out.resize(out.len().div_ceil(512) * 512, 0);
    out.extend_from_slice(&[0u8; 1024]);
    out
}

async fn handle(model: Arc<Mutex<Model>>, req: Request<Incoming>) -> Response<Full<Bytes>> {
    let method = req.method().to_string();
    let uri = req.uri().clone();
    let mut path = uri.path().to_owned();
    // Drop the version: /v1.47/...
    if let Some(rest) = path.strip_prefix("/v1.")
        && let Some(i) = rest.find('/')
    {
        path = rest[i..].to_owned();
    }
    let query: BTreeMap<String, String> = uri
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect();
    let raw = req
        .into_body()
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&raw).unwrap_or(Value::Null);
    let hang = {
        let mut m = model.lock().unwrap();
        m.log.push(Rec {
            method: method.clone(),
            path: path.clone(),
            query: query.clone(),
            body: body.clone(),
        });
        m.hang
            .as_deref()
            .is_some_and(|h| h == format!("{method} {path}"))
    };
    if hang {
        tokio::time::sleep(Duration::from_secs(3600)).await;
    }
    let mut m = model.lock().unwrap();
    let key = format!("{method} {path}");
    if let Some((_, st)) = m.fail.iter().find(|(k, _)| key.ends_with(k.as_str())) {
        return reply(*st, json!({ "message": "injected failure" }));
    }
    let filters: Value = query
        .get("filters")
        .filter(|_| !m.ignore_filters)
        .and_then(|f| serde_json::from_str(f).ok())
        .unwrap_or(Value::Null);
    let segs: Vec<&str> = path.trim_matches('/').split('/').collect();
    match (method.as_str(), segs.as_slice()) {
        ("GET", ["version"]) => match &m.version {
            Some(v) => reply(200, v.clone()),
            None => reply(
                200,
                json!({ "Version": "29.0.0", "ApiVersion": "1.55", "MinAPIVersion": "1.40" }),
            ),
        },
        ("GET", ["info"]) => reply(200, m.info.clone()),
        ("GET", ["images", name, "json"]) => match m.images.get(&decode(name)) {
            Some((id, user)) => reply(200, json!({ "Id": id, "Config": { "User": user } })),
            None => reply(404, json!({ "message": "no such image" })),
        },
        ("POST", ["volumes", "create"]) => {
            let name = body["Name"].as_str().unwrap_or("").to_owned();
            m.volumes.insert(name.clone(), labels_of(&body));
            reply(201, json!({ "Name": name }))
        }
        ("GET", ["volumes"]) => {
            let list: Vec<Value> = m
                .volumes
                .iter()
                .filter(|(_, l)| label_match(l, &filters))
                .map(|(n, l)| json!({ "Name": n, "Labels": l }))
                .collect();
            reply(200, json!({ "Volumes": list }))
        }
        ("DELETE", ["volumes", name]) => {
            if m.volumes.remove(&decode(name)).is_some() {
                reply(204, Value::Null)
            } else {
                reply(404, json!({ "message": "no such volume" }))
            }
        }
        ("POST", ["containers", "create"]) => {
            m.next += 1;
            let id = format!("{:064x}", m.next);
            let name = query.get("name").cloned().unwrap_or_default();
            let image_id = m
                .images
                .get(body["Image"].as_str().unwrap_or(""))
                .map(|i| i.0.clone())
                .unwrap_or_default();
            m.containers.push(Container {
                id: id.clone(),
                name,
                spec: body,
                running: false,
                image_id,
            });
            reply(201, json!({ "Id": id, "Warnings": [] }))
        }
        ("GET", ["containers", "json"]) => {
            let list: Vec<Value> = m
                .containers
                .iter()
                .filter(|c| label_match(&labels_of(&c.spec), &filters))
                .map(|c| {
                    json!({
                        "Id": c.id, "Names": [format!("/{}", c.name)], "Labels": labels_of(&c.spec),
                        "ImageID": c.image_id,
                        "State": if c.running { "running" } else { "exited" },
                    })
                })
                .collect();
            reply(200, json!(list))
        }
        ("GET", ["containers", id, "json"]) => {
            let found = m
                .containers
                .iter()
                .find(|c| c.id == *id || c.name == *id)
                .cloned();
            match found {
                Some(c) => reply(
                    200,
                    json!({
                        "Id": c.id, "Name": format!("/{}", c.name),
                        "Image": c.image_id,
                        "Config": { "Labels": labels_of(&c.spec) },
                        "State": { "Status": if c.running { "running" } else { "exited" }, "Running": c.running },
                    }),
                ),
                None => reply(404, json!({ "message": "no such container" })),
            }
        }
        ("POST", ["containers", id, action @ ("start" | "stop")]) => {
            let up = *action == "start";
            match m
                .containers
                .iter_mut()
                .find(|c| c.id == *id || c.name == *id)
            {
                Some(c) => {
                    let was = c.running;
                    c.running = up;
                    reply(if was == up { 304 } else { 204 }, Value::Null)
                }
                None => reply(404, json!({ "message": "no such container" })),
            }
        }
        ("POST", ["containers", id, "exec"]) => {
            if !m.containers.iter().any(|c| c.id == *id && c.running) {
                return reply(409, json!({ "message": "container is not running" }));
            }
            let cmd = body["Cmd"].as_array().cloned().unwrap_or_default();
            let named = cmd
                .last()
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let code = i64::from(m.missing.contains(&named));
            m.next += 1;
            let exec = format!("exec{}", m.next);
            m.execs.insert(exec.clone(), code);
            reply(201, json!({ "Id": exec }))
        }
        ("POST", ["exec", _, "start"]) => reply(200, Value::Null),
        ("GET", ["exec", exec, "json"]) => match m.execs.get(*exec) {
            Some(code) => reply(200, json!({ "Running": false, "ExitCode": code })),
            None => reply(404, json!({ "message": "no such exec" })),
        },
        ("GET", ["containers", id, "archive"]) => {
            let path = query.get("path").cloned().unwrap_or_default();
            let content = m
                .containers
                .iter()
                .find(|c| c.id == *id || c.name == *id)
                .and_then(|c| m.image_files.get(&c.image_id))
                .and_then(|files| files.get(&path));
            match content {
                Some(text) => Response::builder()
                    .status(200)
                    .header("content-type", "application/x-tar")
                    .body(Full::new(Bytes::from(tar_of(&path, text))))
                    .unwrap(),
                None => reply(404, json!({ "message": "no such file in the container" })),
            }
        }
        ("DELETE", ["containers", id]) => {
            let before = m.containers.len();
            m.containers.retain(|c| c.id != *id && c.name != *id);
            if m.containers.len() < before {
                reply(204, Value::Null)
            } else {
                reply(404, json!({ "message": "no such container" }))
            }
        }
        _ => reply(
            404,
            json!({ "message": format!("fake docker: no route {key}") }),
        ),
    }
}

impl FakeDocker {
    pub async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("docker.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let model = Arc::new(Mutex::new(Model {
            info: json!({}),
            ..Model::default()
        }));
        let m = model.clone();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    break;
                };
                let m = m.clone();
                tokio::spawn(async move {
                    let svc = service_fn(move |req| {
                        let m = m.clone();
                        async move { Ok::<_, Infallible>(handle(m, req).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), svc)
                        .await;
                });
            }
        });
        Self {
            socket,
            model,
            _dir: dir,
        }
    }

    pub fn socket(&self) -> &Path {
        &self.socket
    }

    pub fn log(&self) -> Vec<Rec> {
        self.model.lock().unwrap().log.clone()
    }

    /// A file that containers made from the image have.
    pub fn add_image_file(&self, image: &str, path: &str, content: &str) {
        let mut m = self.model.lock().unwrap();
        let id = m.images[image].0.clone();
        m.image_files
            .entry(id)
            .or_default()
            .insert(path.to_owned(), content.to_owned());
    }

    pub fn add_image(&self, name: &str, id: &str, user: &str) {
        self.model
            .lock()
            .unwrap()
            .images
            .insert(name.to_owned(), (id.to_owned(), user.to_owned()));
    }
}
