//! `api/openapi.json` is committed so others can generate clients from it.

use std::fs;

use serde_json::Value;
use zuis_server::http::openapi;

#[test]
fn t11_the_committed_document_matches_the_code() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/openapi.json");
    let committed = fs::read_to_string(path).expect("api/openapi.json");
    assert!(
        committed == openapi(),
        "api/openapi.json is out of date; run: \
         cargo run -p zuis-server -- openapi > api/openapi.json"
    );
}

#[test]
fn t11_every_route_is_in_the_document() {
    let document: Value = serde_json::from_str(&openapi()).expect("json");
    let mut routes = Vec::new();
    for (path, operations) in document["paths"].as_object().expect("paths") {
        for method in operations.as_object().expect("operations").keys() {
            routes.push(format!("{method} {path}"));
        }
    }
    routes.sort();
    assert_eq!(
        routes,
        [
            "delete /v1/bots/{name}",
            "delete /v1/bots/{name}/queue",
            "delete /v1/bots/{name}/queue/{id}",
            "delete /v1/profiles/{name}",
            "get /v1/auth/clients",
            "get /v1/auth/log",
            "get /v1/auth/oidc/callback",
            "get /v1/auth/oidc/start",
            "get /v1/auth/session",
            "get /v1/auth/status",
            "get /v1/bots",
            "get /v1/bots/{name}",
            "get /v1/bots/{name}/events",
            "get /v1/bots/{name}/queue",
            "get /v1/bots/{name}/screen",
            "get /v1/bots/{name}/sessions",
            "get /v1/bots/{name}/transcript",
            "get /v1/health",
            "get /v1/health/engines",
            "get /v1/logs",
            "get /v1/profiles",
            "get /v1/runtimes",
            "get /v1/settings",
            "get /v1/teams",
            "post /v1/auth/clients",
            "post /v1/auth/clients/{name}/disable",
            "post /v1/auth/clients/{name}/enable",
            "post /v1/auth/clients/{name}/rotate",
            "post /v1/auth/login",
            "post /v1/auth/logout",
            "post /v1/auth/password",
            "post /v1/auth/setup",
            "post /v1/auth/setup-code",
            "post /v1/auth/sign-out-all",
            "post /v1/auth/token",
            "post /v1/bots",
            "post /v1/bots/{name}/interrupt",
            "post /v1/bots/{name}/keys",
            "post /v1/bots/{name}/messages",
            "post /v1/bots/{name}/queue/{id}/move",
            "post /v1/bots/{name}/resize",
            "post /v1/bots/{name}/start",
            "post /v1/bots/{name}/stop",
            "post /v1/profiles",
            "put /v1/profiles/{name}",
            "put /v1/settings",
            "put /v1/teams",
        ]
    );
}

#[test]
fn t11_query_parameters_are_optional_and_in_the_query() {
    let document: Value = serde_json::from_str(&openapi()).expect("json");
    let mut queries = Vec::new();
    for operations in document["paths"].as_object().expect("paths").values() {
        for operation in operations.as_object().expect("operations").values() {
            for p in operation["parameters"].as_array().into_iter().flatten() {
                let name = p["name"].as_str().expect("name");
                match p["in"].as_str() {
                    Some("path") => assert!(["name", "id"].contains(&name), "{name}"),
                    _ => {
                        assert_ne!(p["required"], true, "{name}");
                        queries.push(name.to_owned());
                    }
                }
            }
        }
    }
    queries.sort();
    assert_eq!(
        queries,
        [
            "after", "after", "before", "bot", "code", "epoch", "error", "force", "format",
            "from_bot", "limit", "limit", "limit", "limit", "lines", "offset", "q", "q", "return",
            "sender", "since", "since", "source", "state", "state", "until"
        ]
    );
}

/// Generated clients and `schema.d.ts` name each operation by this id, so two
/// routes with one id break them.
#[test]
fn t11_every_operation_has_an_id_of_its_own() {
    let document: Value = serde_json::from_str(&openapi()).expect("json");
    let mut ids = Vec::new();
    for operations in document["paths"].as_object().expect("paths").values() {
        for operation in operations.as_object().expect("operations").values() {
            ids.push(
                operation["operationId"]
                    .as_str()
                    .expect("operationId")
                    .to_owned(),
            );
        }
    }
    let total = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), total, "an operation id is used twice");
}
