//! The queue and the settings in the database (@ref CORE-14, @ref SERVER-11).

use std::path::Path;
use std::sync::Arc;

use zuis_store::logs::{Direction, LogQuery, LogRow, page};
use zuis_store::queue::{
    Mode, NewMessage, Outcome, Queued, Reason, State, add, cancel, cancel_all, finish, list,
    move_message, put_back, recover, take, waiting_counts,
};
use zuis_store::{Db, SqliteDb, Stmt, open, settings};

const TS: &str = "2026-12-25T10:00:09.000000000Z";

async fn db() -> (Arc<SqliteDb>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("dir");
    let db = open(&dir.path().join("zuis.db")).await.expect("open");
    (Arc::new(db), dir)
}

fn message(bot: &str, text: &str, mode: Mode) -> NewMessage {
    NewMessage {
        bot: bot.into(),
        text: text.into(),
        via: "client-local".into(),
        actor: Some("ci".into()),
        from_bot: Some("bo".into()),
        mode,
        queued_at: "2026-12-25T10:00:00.000000000Z".into(),
    }
}

/// Adds to the queue of `ann`.
async fn put(db: &SqliteDb, text: &str, mode: Mode) -> i64 {
    add(db, &message("ann", text, mode)).await.expect("add").id
}

async fn texts(db: &SqliteDb) -> Vec<String> {
    let queue = list(db, "ann").await.expect("list");
    queue.into_iter().map(|m| m.text).collect()
}

async fn taken(db: &SqliteDb) -> Option<Queued> {
    take(db, "ann").await.expect("take")
}

async fn logged(db: &SqliteDb) -> Vec<LogRow> {
    let all = LogQuery {
        direction: Direction::After(0),
        limit: 10_000,
        bot: None,
        from_bot: None,
        state: None,
        senders: Vec::new(),
        q: None,
        since: None,
        until: None,
    };
    page(db, &all).await.expect("page").rows
}

fn said(rows: &[LogRow]) -> Vec<(&str, &str, Option<&str>)> {
    rows.iter()
        .map(|r| (r.text.as_str(), r.state.as_str(), r.error.as_deref()))
        .collect()
}

#[tokio::test]
async fn messages_wait_in_the_order_they_came_and_each_bot_has_its_own_queue() {
    let (db, _dir) = db().await;
    let a = add(&*db, &message("ann", "a", Mode::Queue)).await.unwrap();
    let x = add(&*db, &message("bea", "x", Mode::Queue)).await.unwrap();
    let b = add(&*db, &message("ann", "b", Mode::Steer)).await.unwrap();
    assert_eq!((a.position, x.position, b.position), (1, 1, 2));
    assert_eq!(texts(&db).await, ["a", "b"]);
    let first = &list(&*db, "ann").await.unwrap()[0];
    let expected = Queued {
        id: a.id,
        bot: "ann".into(),
        text: "a".into(),
        via: "client-local".into(),
        actor: Some("ci".into()),
        from_bot: Some("bo".into()),
        mode: Mode::Queue,
        state: State::Waiting,
        queued_at: "2026-12-25T10:00:00.000000000Z".into(),
    };
    assert_eq!(*first, expected);
    taken(&db).await.expect("head");
    let counts = waiting_counts(&*db).await.unwrap();
    let counts: Vec<_> = counts.iter().map(|(b, n)| (b.as_str(), *n)).collect();
    assert_eq!(counts, [("ann", 1), ("bea", 1)]);
}

#[tokio::test]
async fn a_now_message_goes_before_all_but_earlier_now_messages() {
    let (db, _dir) = db().await;
    put(&db, "a", Mode::Queue).await;
    put(&db, "b", Mode::Steer).await;
    let c = add(&*db, &message("ann", "c", Mode::Now)).await.unwrap();
    let d = add(&*db, &message("ann", "d", Mode::Now)).await.unwrap();
    put(&db, "e", Mode::Queue).await;
    assert_eq!(texts(&db).await, ["c", "d", "a", "b", "e"]);
    assert_eq!((c.position, d.position), (1, 2));
    // With nothing but `now` messages it is at the end.
    let (db, _dir) = self::db().await;
    put(&db, "c", Mode::Now).await;
    put(&db, "d", Mode::Now).await;
    assert_eq!(texts(&db).await, ["c", "d"]);
}

#[tokio::test]
async fn a_message_put_back_is_behind_a_now_message_that_came_while_it_was_typed() {
    let (db, _dir) = db().await;
    let a = put(&db, "a", Mode::Queue).await;
    put(&db, "b", Mode::Queue).await;
    assert_eq!(taken(&db).await.expect("head").id, a);
    let c = add(&*db, &message("ann", "c", Mode::Now)).await.unwrap();
    assert_eq!(c.position, 1);
    // The one being typed is shown first all the same.
    assert_eq!(texts(&db).await, ["a", "c", "b"]);
    assert_eq!(taken(&db).await, None, "one at a time");
    assert!(put_back(&*db, a).await.unwrap());
    assert_eq!(texts(&db).await, ["c", "a", "b"]);
}

#[tokio::test]
async fn a_now_message_put_back_stays_ahead_of_a_later_one() {
    let (db, _dir) = db().await;
    let a = put(&db, "a", Mode::Now).await;
    put(&db, "b", Mode::Queue).await;
    assert_eq!(taken(&db).await.expect("head").id, a);
    let c = add(&*db, &message("ann", "c", Mode::Now)).await.unwrap();
    assert_eq!(c.position, 1, "a message being typed does not count");
    assert!(put_back(&*db, a).await.unwrap());
    assert_eq!(texts(&db).await, ["a", "c", "b"]);
}

#[tokio::test]
async fn a_move_names_waiting_messages_only() {
    let (db, _dir) = db().await;
    let a = put(&db, "a", Mode::Queue).await;
    let b = put(&db, "b", Mode::Queue).await;
    let c = put(&db, "c", Mode::Queue).await;
    let d = put(&db, "d", Mode::Queue).await;
    let x = add(&*db, &message("bea", "x", Mode::Queue))
        .await
        .unwrap()
        .id;
    let moved = async |id, before| move_message(&*db, "ann", id, before).await.unwrap();
    assert!(moved(c, Some(a)).await);
    assert_eq!(texts(&db).await, ["c", "a", "b", "d"]);
    assert!(moved(c, Some(d)).await);
    assert_eq!(texts(&db).await, ["a", "b", "c", "d"]);
    assert!(moved(a, None).await);
    assert_eq!(texts(&db).await, ["b", "c", "d", "a"]);
    assert!(moved(d, Some(d)).await);
    assert_eq!(texts(&db).await, ["b", "c", "d", "a"]);
    // Neither a message that is being typed, nor one of another bot, nor one
    // that is not there.
    assert_eq!(taken(&db).await.expect("head").id, b);
    for (id, before) in [
        (b, None),
        (b, Some(c)),
        (b, Some(b)),
        (c, Some(b)),
        (x, Some(c)),
        (c, Some(x)),
        (c, Some(999)),
        (999, Some(c)),
        (999, None),
    ] {
        assert!(!moved(id, before).await, "{id} {before:?}");
        assert_eq!(texts(&db).await, ["b", "c", "d", "a"], "{id} {before:?}");
    }
    assert_eq!(list(&*db, "bea").await.unwrap()[0].id, x);
}

#[tokio::test]
async fn a_finished_message_leaves_with_one_row_in_the_log() {
    let (db, _dir) = db().await;
    let mut ids = Vec::new();
    for (text, outcome) in [
        ("a", Outcome::Delivered),
        ("b", Outcome::Uncertain),
        ("c", Outcome::Failed("engine_failed".into())),
    ] {
        let id = put(&db, text, Mode::Steer).await;
        assert!(!finish(&*db, id, &outcome, TS).await.unwrap(), "waiting");
        assert_eq!(taken(&db).await.expect("head").id, id);
        assert!(finish(&*db, id, &outcome, TS).await.unwrap());
        assert!(!finish(&*db, id, &outcome, TS).await.unwrap(), "gone");
        assert!(!put_back(&*db, id).await.unwrap());
        ids.push(id);
    }
    assert!(texts(&db).await.is_empty());
    let rows = logged(&db).await;
    assert_eq!(
        said(&rows),
        [
            ("a", "delivered", None),
            ("b", "uncertain", None),
            ("c", "failed", Some("engine_failed")),
        ]
    );
    let first = &rows[0];
    assert_eq!(first.ts, TS);
    assert_eq!(first.via, "client-local");
    assert_eq!(first.actor.as_deref(), Some("ci"));
    assert_eq!(first.from_bot.as_deref(), Some("bo"));
    assert_eq!(first.bot, "ann");
    assert_eq!(first.mode.as_deref(), Some("steer"));
    assert_eq!(first.queue_id, Some(ids[0]));
    assert_eq!(
        first.queued_at.as_deref(),
        Some("2026-12-25T10:00:00.000000000Z")
    );
}

#[tokio::test]
async fn a_cancel_takes_waiting_messages_only_and_writes_them_oldest_first() {
    let (db, _dir) = db().await;
    let a = put(&db, "a", Mode::Queue).await;
    let b = put(&db, "b", Mode::Queue).await;
    let c = put(&db, "c", Mode::Queue).await;
    let d = put(&db, "d", Mode::Now).await;
    add(&*db, &message("bea", "x", Mode::Queue)).await.unwrap();
    assert_eq!(taken(&db).await.expect("head").id, d);
    let deleted = async |bot, id| cancel(&*db, bot, id, Reason::Deleted, TS).await.unwrap();
    assert!(!deleted("ann", d).await, "being typed");
    assert!(!deleted("bea", b).await, "another bot");
    assert!(deleted("ann", b).await);
    assert!(!deleted("ann", b).await, "gone");
    // The order of the queue is not the order of age.
    assert!(move_message(&*db, "ann", c, Some(a)).await.unwrap());
    let n = cancel_all(&*db, "ann", Reason::BotStopped, TS)
        .await
        .unwrap();
    assert_eq!(n, 2);
    assert_eq!(texts(&db).await, ["d"]);
    assert_eq!(list(&*db, "bea").await.unwrap().len(), 1);
    assert_eq!(
        said(&logged(&db).await),
        [
            ("b", "cancelled", Some("deleted")),
            ("a", "cancelled", Some("bot_stopped")),
            ("c", "cancelled", Some("bot_stopped")),
        ]
    );
    let n = cancel_all(&*db, "bea", Reason::BotRemoved, TS)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(logged(&db).await[3].error.as_deref(), Some("bot_removed"));
}

#[tokio::test]
async fn after_a_restart_what_was_being_typed_is_uncertain_and_the_rest_waits() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    let db = open(&path).await.expect("open");
    put(&db, "a", Mode::Queue).await;
    put(&db, "b", Mode::Queue).await;
    add(&db, &message("bea", "x", Mode::Queue)).await.unwrap();
    take(&db, "ann").await.unwrap().expect("a");
    take(&db, "bea").await.unwrap().expect("x");
    drop(db);
    let db = open(&path).await.expect("again");
    assert_eq!(recover(&db, TS).await.unwrap(), 2);
    assert_eq!(recover(&db, TS).await.unwrap(), 0);
    assert_eq!(texts(&db).await, ["b"]);
    assert_eq!(
        said(&logged(&db).await),
        [("a", "uncertain", None), ("x", "uncertain", None)]
    );
}

#[tokio::test]
async fn an_id_is_never_used_again() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    let db = open(&path).await.expect("open");
    let first = put(&db, "a", Mode::Queue).await;
    let last = put(&db, "b", Mode::Queue).await;
    assert!(cancel(&db, "ann", last, Reason::Deleted, TS).await.unwrap());
    drop(db);
    let db = open(&path).await.expect("again");
    let next = put(&db, "c", Mode::Queue).await;
    assert!(next > last && last > first, "{first} {last} {next}");
}

/// Two writers of their own, as two calls at the same time.
async fn two(path: &Path) -> (Arc<SqliteDb>, Arc<SqliteDb>) {
    let first = open(path).await.expect("open");
    (
        Arc::new(first),
        Arc::new(SqliteDb::open(path).expect("open")),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_take_and_a_move_or_a_delete_at_the_same_time_have_one_winner() {
    let dir = tempfile::tempdir().expect("dir");
    let (db, other) = two(&dir.path().join("zuis.db")).await;
    let mut took_first = [0, 0];
    for round in 0..200 {
        let a = put(&db, "a", Mode::Queue).await;
        let b = put(&db, "b", Mode::Queue).await;
        let delete = round % 2 == 0;
        let (x, y) = (db.clone(), other.clone());
        let taking = async move { take(&*x, "ann").await.unwrap() };
        let changing = async move {
            if delete {
                cancel(&*y, "ann", a, Reason::Deleted, TS).await.unwrap()
            } else {
                move_message(&*y, "ann", a, None).await.unwrap()
            }
        };
        // Neither side is always the first to be started.
        let (taking, changing) = if round % 4 < 2 {
            let taking = tokio::spawn(taking);
            (taking, tokio::spawn(changing))
        } else {
            let changing = tokio::spawn(changing);
            (tokio::spawn(taking), changing)
        };
        let (took, changed) = (
            taking.await.unwrap().expect("one waits"),
            changing.await.unwrap(),
        );
        // Either `a` was taken and the change found it gone, or it was changed
        // and the take got `b`.
        assert_eq!(took.id == a, !changed, "round {round}");
        assert!(took.id == a || took.id == b, "round {round}");
        took_first[usize::from(changed)] += 1;
        let waiting: Vec<i64> = list(&*db, "ann")
            .await
            .unwrap()
            .iter()
            .map(|m| m.id)
            .collect();
        let gone = logged(&db)
            .await
            .iter()
            .filter(|r| r.queue_id == Some(a))
            .count();
        assert_eq!(
            usize::from(waiting.contains(&a)) + gone,
            1,
            "round {round}: `a` is in one table"
        );
        assert!(
            finish(&*db, took.id, &Outcome::Delivered, TS)
                .await
                .unwrap()
        );
        cancel_all(&*db, "ann", Reason::BotStopped, TS)
            .await
            .unwrap();
    }
    // Not a proof of anything, but a run where one side always wins shows less.
    eprintln!(
        "take first: {}, change first: {}",
        took_first[0], took_first[1]
    );
}

/// Every message is in the queue or has its row, never both and never neither.
async fn in_one_place(db: &SqliteDb, all: &[i64]) -> (usize, usize) {
    let waiting = list(db, "ann").await.unwrap();
    let rows = logged(db).await;
    let mut seen: Vec<i64> = waiting.iter().map(|m| m.id).collect();
    seen.extend(rows.iter().filter_map(|r| r.queue_id));
    seen.sort_unstable();
    assert_eq!(seen, all);
    (waiting.len(), rows.len())
}

/// A write that fails, made with a trigger, which no code of zuis has.
async fn fail(db: &SqliteDb, on: &str) {
    let sql = format!("CREATE TRIGGER broken BEFORE {on} BEGIN SELECT RAISE(ABORT, 'broken'); END");
    db.batch(vec![Stmt::new(sql)]).await.expect("trigger");
}

#[tokio::test]
async fn a_message_that_cannot_leave_stays_whole() {
    for broken in ["DELETE ON send_queue", "INSERT ON logs"] {
        let (db, _dir) = db().await;
        let a = put(&db, "a", Mode::Queue).await;
        let b = put(&db, "b", Mode::Queue).await;
        taken(&db).await.expect("a");
        fail(&db, broken).await;
        assert!(finish(&*db, a, &Outcome::Delivered, TS).await.is_err());
        assert!(cancel(&*db, "ann", b, Reason::Deleted, TS).await.is_err());
        assert!(
            cancel_all(&*db, "ann", Reason::BotStopped, TS)
                .await
                .is_err()
        );
        assert!(recover(&*db, TS).await.is_err());
        assert_eq!(in_one_place(&db, &[a, b]).await, (2, 0), "{broken}");
    }
}

const CRASH: &str = "ZUIS_TEST_CRASH_DB";

/// Not a test of its own: the process that is killed below.
#[tokio::test]
async fn crash_child() {
    let Some(path) = std::env::var_os(CRASH) else {
        return;
    };
    let db = open(Path::new(&path)).await.expect("open");
    while let Some(head) = take(&db, "ann").await.unwrap() {
        finish(&db, head.id, &Outcome::Delivered, TS).await.unwrap();
    }
}

#[tokio::test]
async fn a_process_killed_between_two_writes_leaves_neither_or_both() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("zuis.db");
    let db = open(&path).await.expect("open");
    let mut all = Vec::new();
    for n in 0..1500 {
        all.push(put(&db, &format!("message {n}"), Mode::Queue).await);
    }
    let mut left = all.len();
    for round in 0..30 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_child"])
            .env(CRASH, &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("child");
        // A different moment each time.
        std::thread::sleep(std::time::Duration::from_millis(20 + round * 7 % 60));
        child.kill().expect("kill");
        child.wait().expect("wait");
        let (waiting, _) = in_one_place(&db, &all).await;
        left = waiting;
        // What the kill cut off is put back, as if nothing had been typed.
        for message in list(&db, "ann").await.unwrap() {
            if message.state == State::Sending {
                assert!(put_back(&db, message.id).await.unwrap());
            }
        }
    }
    assert!(left < all.len(), "no child got as far as a write");
}

#[tokio::test]
async fn settings_are_written_by_name_and_read_whole() {
    let (db, _dir) = db().await;
    assert!(settings::read(&*db).await.unwrap().is_empty());
    settings::write(&*db, &[("auto_trust", "true"), ("other", "1")])
        .await
        .unwrap();
    settings::write(&*db, &[("auto_trust", "false")])
        .await
        .unwrap();
    let read = settings::read(&*db).await.unwrap();
    let read: Vec<_> = read.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    assert_eq!(read, [("auto_trust", "false"), ("other", "1")]);
}
