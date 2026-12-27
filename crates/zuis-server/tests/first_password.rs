//! The first password is set once, also when browsers race for it (@ref SERVER-5).

use std::sync::Arc;

use zuis_server::auth::Auth;
use zuis_server::auth::browser::TryRefusal;
use zuis_store::auth as store;

async fn auth() -> (tempfile::TempDir, Arc<zuis_store::SqliteDb>, Arc<Auth>) {
    let dir = tempfile::tempdir().expect("dir");
    let db = Arc::new(
        zuis_store::open(&dir.path().join("zuis.db"))
            .await
            .expect("open"),
    );
    let auth = Arc::new(Auth::on(vec![7; 32], Arc::clone(&db)));
    (dir, db, auth)
}

#[tokio::test]
async fn a_second_first_password_is_refused_and_the_hash_stays() {
    let (_dir, db, auth) = auth().await;
    auth.set_first_password("the first password, long", "a")
        .await
        .expect("the first one");
    let before = store::password_hash(&*db).await.unwrap().expect("a hash");
    let second = auth
        .set_first_password("the second password, long", "b")
        .await;
    assert!(matches!(second, Err(TryRefusal::Wrong)));
    assert_eq!(store::password_hash(&*db).await.unwrap(), Some(before));
}

#[tokio::test]
async fn of_browsers_that_race_for_the_first_password_one_wins() {
    let (_dir, db, auth) = auth().await;
    let tries: Vec<_> = (0..6)
        .map(|n| {
            let auth = Arc::clone(&auth);
            tokio::spawn(async move {
                auth.set_first_password(&format!("password number {n}, long"), "keep")
                    .await
            })
        })
        .collect();
    let mut won = 0;
    for t in tries {
        match t.await.expect("task") {
            Ok(()) => won += 1,
            Err(TryRefusal::Wrong) => {}
            Err(_) => panic!("another refusal"),
        }
    }
    assert_eq!(won, 1, "exactly one browser set the password");
    assert!(store::password_hash(&*db).await.unwrap().is_some());
}
