//! The store API of the four auth tables (@ref SERVER-5, @ref SERVER-8).

use zuis_store::auth::{self, Audit};
use zuis_store::{Db, DbError, SqliteDb, Stmt, open};

const ARGON: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaGhhc2hoYXNoaGFzaA";

async fn new_db() -> (tempfile::TempDir, SqliteDb) {
    let dir = tempfile::tempdir().expect("dir");
    let db = open(&dir.path().join("zuis.db")).await.expect("open");
    (dir, db)
}

async fn raw(db: &SqliteDb, sql: &str) -> Vec<zuis_store::Row> {
    db.query(Stmt::new(sql)).await.expect(sql)
}

#[tokio::test]
async fn the_first_password_is_set_only_when_none_is_and_never_replaces() {
    let (_dir, db) = new_db().await;
    assert!(auth::set_first_password(&db, "clear", 1).await.is_err());
    assert!(auth::set_first_password(&db, ARGON, 1).await.unwrap());
    let other = format!("{ARGON}x");
    assert!(!auth::set_first_password(&db, &other, 2).await.unwrap());
    assert_eq!(
        auth::password_hash(&db).await.unwrap().as_deref(),
        Some(ARGON),
        "the hash is untouched"
    );
    // A change still replaces it.
    auth::set_password(&db, &other, 3).await.unwrap();
    assert!(!auth::set_first_password(&db, ARGON, 4).await.unwrap());
}

#[tokio::test]
async fn the_password_is_one_argon2id_hash_that_is_replaced() {
    let (_dir, db) = new_db().await;
    assert_eq!(auth::password_hash(&db).await.unwrap(), None);
    let clear = auth::set_password(&db, "correct horse battery", 1).await;
    assert!(clear.is_err(), "a clear password is refused");
    auth::set_password(&db, ARGON, 1).await.unwrap();
    let other = format!("{ARGON}x");
    auth::set_password(&db, &other, 2).await.unwrap();
    assert_eq!(
        auth::password_hash(&db).await.unwrap().as_deref(),
        Some(other.as_str())
    );
    assert_eq!(raw(&db, "SELECT 1 FROM instance_password").await.len(), 1);
    let second = "INSERT INTO instance_password (only, hash, changed_at) VALUES (2, 'x', 0)";
    assert!(
        db.batch(vec![Stmt::new(second)]).await.is_err(),
        "one row at most"
    );
}

#[tokio::test]
async fn a_client_keeps_only_the_hash_of_its_secret() {
    let (_dir, db) = new_db().await;
    auth::add_client(&db, "local", "s3cret", 10).await.unwrap();
    let again = auth::add_client(&db, "local", "x", 11).await;
    assert!(matches!(again, Err(DbError::Constraint(_))), "{again:?}");

    let stored = raw(&db, "SELECT secret_sha256 FROM machine_clients").await;
    assert_eq!(
        stored[0].text("secret_sha256").unwrap(),
        auth::sha256_hex("s3cret")
    );
    assert_eq!(
        auth::sha256_hex("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let client = auth::client(&db, "local").await.unwrap().unwrap();
    assert_eq!(
        (client.generation, client.disabled, client.created_at),
        (1, false, 10)
    );
    let ok = auth::client_with_secret(&db, "local", "s3cret")
        .await
        .unwrap();
    assert_eq!(ok, Some(client));
    assert_eq!(
        auth::client_with_secret(&db, "local", "wrong")
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        auth::client_with_secret(&db, "nobody", "s3cret")
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn rotating_adds_one_and_disabling_keeps_the_row() {
    let (_dir, db) = new_db().await;
    auth::add_client(&db, "a", "one", 1).await.unwrap();
    auth::add_client(&db, "b", "two", 2).await.unwrap();
    assert_eq!(
        auth::rotate_client(&db, "a", "three").await.unwrap(),
        Some(2)
    );
    assert_eq!(
        auth::rotate_client(&db, "a", "four").await.unwrap(),
        Some(3)
    );
    assert_eq!(auth::rotate_client(&db, "none", "x").await.unwrap(), None);
    assert!(
        auth::client_with_secret(&db, "a", "three")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        auth::client_with_secret(&db, "a", "four")
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(auth::client(&db, "b").await.unwrap().unwrap().generation, 1);

    assert!(auth::set_client_disabled(&db, "a", true).await.unwrap());
    assert!(!auth::set_client_disabled(&db, "none", true).await.unwrap());
    let all = auth::clients(&db).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|c| (c.name.as_str(), c.disabled))
            .collect::<Vec<_>>(),
        [("a", true), ("b", false)]
    );
    assert!(auth::set_client_disabled(&db, "a", false).await.unwrap());
    assert!(!auth::client(&db, "a").await.unwrap().unwrap().disabled);
}

#[tokio::test]
async fn a_session_keeps_only_the_hash_of_its_cookie() {
    let (_dir, db) = new_db().await;
    auth::add_session(&db, "cookie-1", "csrf-1", "web-password", None, 100)
        .await
        .unwrap();
    let again = auth::add_session(&db, "cookie-1", "c", "web-oidc", Some("u"), 101).await;
    assert!(matches!(again, Err(DbError::Constraint(_))), "{again:?}");
    let bad_via = auth::add_session(&db, "c2", "c", "client-local", None, 101).await;
    assert!(bad_via.is_err(), "a session is a browser's");

    let stored = raw(&db, "SELECT cookie_sha256 FROM web_sessions").await;
    assert_eq!(
        stored[0].text("cookie_sha256").unwrap(),
        auth::sha256_hex("cookie-1")
    );

    let s = auth::session(&db, "cookie-1").await.unwrap().unwrap();
    assert_eq!(
        (
            s.csrf.as_str(),
            s.via.as_str(),
            s.actor,
            s.created_at,
            s.last_used_at
        ),
        ("csrf-1", "web-password", None, 100, 100)
    );
    assert!(auth::session(&db, "cookie-2").await.unwrap().is_none());

    assert!(auth::touch_session(&db, "cookie-1", 150).await.unwrap());
    assert!(!auth::touch_session(&db, "cookie-2", 150).await.unwrap());
    let s = auth::session(&db, "cookie-1").await.unwrap().unwrap();
    assert_eq!((s.created_at, s.last_used_at), (100, 150));
}

#[tokio::test]
async fn sessions_end_one_by_one_all_but_one_or_by_age() {
    let (_dir, db) = new_db().await;
    for (i, cookie) in ["a", "b", "c", "d"].into_iter().enumerate() {
        auth::add_session(&db, cookie, "x", "web-oidc", Some("sub"), 100 + i as i64)
            .await
            .unwrap();
    }
    assert!(auth::end_session(&db, "a").await.unwrap());
    assert!(!auth::end_session(&db, "a").await.unwrap());
    assert_eq!(auth::sessions(&db).await.unwrap().len(), 3);

    // "b" began first and "c" was used last.
    auth::touch_session(&db, "c", 900).await.unwrap();
    assert_eq!(
        auth::end_old_sessions(&db, 102, 0).await.unwrap(),
        1,
        "began before 102: b"
    );
    assert_eq!(
        auth::end_old_sessions(&db, 0, 500).await.unwrap(),
        1,
        "used before 500: d"
    );
    assert!(auth::session(&db, "c").await.unwrap().is_some());

    auth::add_session(&db, "e", "x", "web-password", None, 1000)
        .await
        .unwrap();
    assert_eq!(auth::end_sessions_except(&db, Some("e")).await.unwrap(), 1);
    assert!(auth::session(&db, "e").await.unwrap().is_some());
    assert_eq!(auth::end_sessions_except(&db, None).await.unwrap(), 1);
    assert!(auth::sessions(&db).await.unwrap().is_empty());
}

fn entry(at: i64, action: &str) -> Audit {
    Audit {
        at,
        via: "client-local".into(),
        actor: Some("local".into()),
        action: action.into(),
        target: Some("bot-1".into()),
        size: None,
        outcome: "ok".into(),
    }
}

#[tokio::test]
async fn the_log_only_grows_and_reads_newest_first() {
    let (_dir, db) = new_db().await;
    // The same second twice: the order is the order of writing.
    for (at, action) in [(5, "bot.start"), (5, "bot.send"), (6, "bot.stop")] {
        auth::audit_append(&db, &entry(at, action)).await.unwrap();
    }
    let failed = Audit {
        via: "setup".into(),
        actor: None,
        target: None,
        outcome: "denied".into(),
        ..entry(7, "auth.login")
    };
    auth::audit_append(&db, &failed).await.unwrap();

    let two = auth::audit_newest(&db, 2).await.unwrap();
    assert_eq!(two, [failed, entry(6, "bot.stop")]);
    let all = auth::audit_newest(&db, 100).await.unwrap();
    let actions: Vec<_> = all.iter().map(|a| a.action.as_str()).collect();
    assert_eq!(actions, ["auth.login", "bot.stop", "bot.send", "bot.start"]);

    let bad = Audit {
        via: "nobody".into(),
        ..entry(8, "x")
    };
    assert!(
        auth::audit_append(&db, &bad).await.is_err(),
        "via is one of the five"
    );

    let sent = Audit {
        size: Some(42),
        ..entry(5, "bot.send")
    };
    auth::audit_append(&db, &sent).await.unwrap();
    assert_eq!(auth::audit_newest(&db, 1).await.unwrap(), [sent]);
    let negative = Audit {
        size: Some(-1),
        ..entry(5, "x")
    };
    assert!(
        auth::audit_append(&db, &negative).await.is_err(),
        "a size is not negative"
    );
}

#[tokio::test]
async fn a_client_name_is_lowercase_letters_digits_and_hyphens_from_one_to_32() {
    let (_dir, db) = new_db().await;
    let long = format!("a{}", "b".repeat(31));
    for good in ["a", "local", "ci-2", "a-", &long] {
        auth::add_client(&db, good, "s", 1).await.expect(good);
    }
    let too_long = format!("a{}", "b".repeat(32));
    for bad in [
        "", "A", "Local", "1a", "-a", "a b", "a_b", "a.b", "é", "a\n", &too_long,
    ] {
        let failed = auth::add_client(&db, bad, "s", 1).await;
        assert!(
            matches!(failed, Err(DbError::Constraint(_))),
            "{bad:?}: {failed:?}"
        );
    }
    assert_eq!(auth::clients(&db).await.unwrap().len(), 5);
}

#[tokio::test]
async fn the_log_takes_none_for_a_write_made_while_auth_is_off() {
    let (_dir, db) = new_db().await;
    let off = Audit {
        via: "none".into(),
        actor: None,
        ..entry(1, "POST /v1/bots")
    };
    auth::audit_append(&db, &off).await.unwrap();
    assert_eq!(auth::audit_newest(&db, 1).await.unwrap(), [off]);
}
