use super::*;

#[test]
fn t16_a_server_does_not_get_the_pane_variables() {
    let vars = ["HERDR_ENV", "HERDR_SOCKET_PATH", "PATH", "MY_HERDR_X"]
        .map(|k| (OsString::from(k), OsString::from("1")));
    let kept: Vec<_> = inherited(vars.into_iter())
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(kept, ["PATH", "MY_HERDR_X"]);
}

fn names(env: Vec<(OsString, OsString)>) -> Vec<String> {
    env.into_iter()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect()
}

const SECRETS: [&str; 6] = [
    "ZUIS_AUTH_OIDC_CLIENT_SECRET",
    "ZUIS_AUTH_LOCAL",
    "ZUIS_CLIENT_ID",
    "ZUIS_CLIENT_SECRET",
    "ZUIS_CLIENT_SECRET_FILE",
    "HERDR_SOCKET_PATH",
];

// @proves api.herdr-env
#[test]
fn t17_no_herdr_process_gets_an_auth_variable_from_our_environment_or_the_caller() {
    let all = || {
        SECRETS
            .iter()
            .chain(["PATH", "ZUIS_AUTH", "ZUIS_PUBLIC_URL"].iter())
            .map(|k| (OsString::from(k), OsString::from("v")))
            .collect::<Vec<_>>()
    };
    let want = ["PATH", "ZUIS_AUTH", "ZUIS_PUBLIC_URL"];
    assert_eq!(names(inherited(all().into_iter())), want);
    let given = HerdrConfig::session("s", std::path::Path::new("/c"), "/l".into()).with_env(all());
    assert_eq!(names(environment(&given)), want);
}
