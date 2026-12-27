//! Tries of the password that come together are checked one at a time
//! (@ref SERVER-8): a burst is one guess, not as many as were sent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use zuis_server::auth::Auth;
use zuis_server::auth::browser::TryRefusal;

const RIGHT: &str = "the right password, long enough";

async fn auth() -> (tempfile::TempDir, Arc<Auth>) {
    let dir = tempfile::tempdir().expect("dir");
    let db = Arc::new(
        zuis_store::open(&dir.path().join("zuis.db"))
            .await
            .expect("open"),
    );
    let auth = Arc::new(Auth::on(vec![7; 32], db));
    auth.set_first_password(RIGHT, "keep").await.expect("set");
    (dir, auth)
}

/// How many answers were `Wrong` (the password was checked and failed) and how
/// many were `TooMany` (it was not checked).
fn count(answers: Vec<Result<(), TryRefusal>>) -> (usize, usize, usize) {
    let (mut wrong, mut too_many, mut other) = (0, 0, 0);
    for answer in answers {
        match answer {
            Err(TryRefusal::Wrong) => wrong += 1,
            Err(TryRefusal::TooMany(_)) => too_many += 1,
            _ => other += 1,
        }
    }
    (wrong, too_many, other)
}

// @proves api.tries
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_wrong_logins_at_once_are_one_check_and_the_rest_wait() {
    let (_dir, auth) = auth().await;
    let now = Instant::now();
    let tries: Vec<_> = (0..50)
        .map(|_| {
            let auth = Arc::clone(&auth);
            tokio::spawn(async move { auth.login("a wrong password, long", now).await.map(drop) })
        })
        .collect();
    let mut answers = Vec::new();
    for t in tries {
        answers.push(t.await.expect("task"));
    }
    // `Wrong` is only answered after the check, so this counts the checks.
    assert_eq!(count(answers), (1, 49, 0));
    // The wait ends, and the right password works.
    let later = now + Duration::from_secs(2);
    assert!(auth.login(RIGHT, later).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fifty_wrong_changes_of_the_password_at_once_are_one_check() {
    let (_dir, auth) = auth().await;
    let now = Instant::now();
    let tries: Vec<_> = (0..50)
        .map(|_| {
            let auth = Arc::clone(&auth);
            tokio::spawn(async move {
                auth.change_password("a wrong password, long", "another new password", None, now)
                    .await
            })
        })
        .collect();
    let mut answers = Vec::new();
    for t in tries {
        answers.push(t.await.expect("task"));
    }
    assert_eq!(count(answers), (1, 49, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_login_and_a_change_share_the_one_check() {
    let (_dir, auth) = auth().await;
    let now = Instant::now();
    let mut tries = Vec::new();
    for n in 0..20 {
        let auth = Arc::clone(&auth);
        tries.push(tokio::spawn(async move {
            if n % 2 == 0 {
                auth.login("a wrong password, long", now).await.map(drop)
            } else {
                auth.change_password("a wrong password, long", "another new password", None, now)
                    .await
            }
        }));
    }
    let mut answers = Vec::new();
    for t in tries {
        answers.push(t.await.expect("task"));
    }
    assert_eq!(count(answers), (1, 19, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ids_made_up_for_tokens_do_not_end_the_wait_of_a_client() {
    let (_dir, auth) = auth().await;
    let (_, secret) = auth.add_client("scripty").await.expect("client");
    let start = Instant::now();
    for at in [0, 2, 5] {
        let late = start + Duration::from_secs(at);
        assert!(auth.token("scripty", "wrong", late).await.is_err());
    }
    // Waiting until 9 seconds now. A burst of ids nobody has.
    let now = start + Duration::from_secs(5);
    for i in 0..4200 {
        let _ = auth.token(&format!("made-up-{i}"), "x", now).await;
    }
    let held = auth
        .token("scripty", &secret, start + Duration::from_secs(6))
        .await;
    assert!(
        matches!(held, Err(zuis_server::auth::TokenRefusal::TooMany(_))),
        "still waiting"
    );
    assert!(
        auth.token("scripty", &secret, start + Duration::from_secs(10))
            .await
            .is_ok()
    );
}
