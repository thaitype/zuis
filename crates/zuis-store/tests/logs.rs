//! Reading and writing the send log (@ref SERVER-6).

use std::sync::Arc;

use zuis_store::logs::{Direction, LogQuery, NewLog, Sender, db_size, epoch, insert, page};
use zuis_store::{Db, SqliteDb, Stmt, open};

async fn db() -> (Arc<SqliteDb>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("dir");
    let db = open(&dir.path().join("zuis.db")).await.expect("open");
    (Arc::new(db), dir)
}

fn row(n: usize) -> NewLog {
    NewLog {
        ts: format!("2026-12-25T10:00:{n:02}.000000000Z"),
        via: "client-local".into(),
        actor: Some("ci".into()),
        from_bot: None,
        bot: "ann".into(),
        text: format!("message {n}"),
        state: "delivered".into(),
        error: None,
        mode: None,
    }
}

async fn fill(db: &SqliteDb, n: usize) {
    for i in 1..=n {
        insert(db, &row(i)).await.expect("insert");
    }
}

fn query(direction: Direction, limit: u32) -> LogQuery {
    LogQuery {
        direction,
        limit,
        bot: None,
        from_bot: None,
        state: None,
        senders: Vec::new(),
        q: None,
        since: None,
        until: None,
    }
}

async fn ids(db: &SqliteDb, q: &LogQuery) -> Vec<i64> {
    page(db, q)
        .await
        .expect("page")
        .rows
        .iter()
        .map(|r| r.id)
        .collect()
}

#[tokio::test]
async fn a_page_before_gives_the_newest_rows_ascending_and_says_if_there_are_more() {
    let (db, _dir) = db().await;
    fill(&db, 10).await;
    let latest = page(&*db, &query(Direction::Latest, 4)).await.unwrap();
    assert_eq!(
        latest.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        [7, 8, 9, 10]
    );
    assert!(latest.has_more);
    assert_eq!(latest.next, 10);
    // Back from the oldest of them.
    let back = page(&*db, &query(Direction::Before(7), 4)).await.unwrap();
    assert_eq!(
        back.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        [3, 4, 5, 6]
    );
    assert!(back.has_more);
    let last = page(&*db, &query(Direction::Before(3), 4)).await.unwrap();
    assert_eq!(last.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2]);
    assert!(!last.has_more, "the first rows are reached");
    // Exactly the rows there are is not "more".
    let all = page(&*db, &query(Direction::Latest, 10)).await.unwrap();
    assert_eq!((all.rows.len(), all.has_more), (10, false));
    let one_less = page(&*db, &query(Direction::Latest, 9)).await.unwrap();
    assert_eq!((one_less.rows.len(), one_less.has_more), (9, true));
}

#[tokio::test]
async fn a_page_after_gives_the_oldest_rows_after_the_cursor() {
    let (db, _dir) = db().await;
    fill(&db, 10).await;
    let first = page(&*db, &query(Direction::After(0), 4)).await.unwrap();
    assert_eq!(
        first.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert!(first.has_more);
    assert_eq!(first.next, 4);
    let mut seen = vec![];
    let mut cursor = 0;
    loop {
        let p = page(&*db, &query(Direction::After(cursor), 3))
            .await
            .unwrap();
        seen.extend(p.rows.iter().map(|r| r.id));
        cursor = p.next;
        if !p.has_more {
            break;
        }
    }
    assert_eq!(seen, (1..=10).collect::<Vec<_>>());
    assert_eq!(cursor, 10);
}

#[tokio::test]
async fn an_empty_page_still_has_a_next_and_nothing_more() {
    let (db, _dir) = db().await;
    // An empty log.
    for direction in [Direction::Latest, Direction::After(0), Direction::Before(5)] {
        let p = page(&*db, &query(direction, 5)).await.unwrap();
        assert!(p.rows.is_empty() && !p.has_more, "{direction:?}");
    }
    assert_eq!(
        page(&*db, &query(Direction::Latest, 5)).await.unwrap().next,
        0
    );
    assert_eq!(
        page(&*db, &query(Direction::After(0), 5))
            .await
            .unwrap()
            .next,
        0
    );

    fill(&db, 5).await;
    // Past the end: the cursor stays where it was told, or at the end.
    let p = page(&*db, &query(Direction::After(5), 5)).await.unwrap();
    assert!(p.rows.is_empty() && !p.has_more);
    assert_eq!(p.next, 5);
    // Before the first row: nothing, and next leads to what is after it.
    let p = page(&*db, &query(Direction::Before(1), 5)).await.unwrap();
    assert!(p.rows.is_empty() && !p.has_more);
    assert_eq!(p.next, 0);
    // A filter that matches nothing: next is the end of the log, so a reader
    // that polls does not read the same rows again.
    let mut none = query(Direction::Latest, 5);
    none.bot = Some("nobody".into());
    let p = page(&*db, &none).await.unwrap();
    assert!(p.rows.is_empty() && !p.has_more);
    assert_eq!(p.next, 5);
    // And the next row after it is found by that cursor.
    insert(&*db, &row(6)).await.unwrap();
    assert_eq!(ids(&db, &query(Direction::After(p.next), 5)).await, [6]);
}

#[tokio::test]
async fn without_a_cursor_the_answer_is_the_newest_page() {
    let (db, _dir) = db().await;
    fill(&db, 6).await;
    // `neither` and `before=latest` are one direction in the store: the server
    // maps both to `Latest`; here it is that direction.
    let p = page(&*db, &query(Direction::Latest, 3)).await.unwrap();
    assert_eq!(p.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [4, 5, 6]);
    assert_eq!(p.next, 6);
}

#[tokio::test]
async fn gaps_in_the_ids_are_not_a_problem_and_ids_are_not_reused() {
    let (db, _dir) = db().await;
    fill(&db, 8).await;
    // Rows go away only by hand, as after a restore.
    db.batch(vec![Stmt::new("DELETE FROM logs WHERE id IN (3, 4, 8)")])
        .await
        .unwrap();
    assert_eq!(
        ids(&db, &query(Direction::After(0), 50)).await,
        [1, 2, 5, 6, 7]
    );
    assert_eq!(ids(&db, &query(Direction::Before(5), 2)).await, [1, 2]);
    assert_eq!(ids(&db, &query(Direction::After(2), 1)).await, [5]);
    let p = page(&*db, &query(Direction::After(2), 2)).await.unwrap();
    assert_eq!((p.rows.len(), p.next, p.has_more), (2, 6, true));
    // AUTOINCREMENT: the id of the deleted newest row is not given again.
    insert(&*db, &row(9)).await.unwrap();
    assert_eq!(ids(&db, &query(Direction::Latest, 1)).await, [9]);
}

fn with(f: impl FnOnce(&mut LogQuery)) -> LogQuery {
    let mut q = query(Direction::After(0), 50);
    f(&mut q);
    q
}

async fn mixed(db: &SqliteDb) {
    let make =
        |via: &str, actor: Option<&str>, from: Option<&str>, bot: &str, text: &str, state: &str| {
            NewLog {
                ts: String::new(),
                via: via.into(),
                actor: actor.map(str::to_owned),
                from_bot: from.map(str::to_owned),
                bot: bot.into(),
                text: text.into(),
                state: state.into(),
                error: (state == "failed").then(|| "bot_blocked".to_owned()),
                mode: None,
            }
        };
    let rows = [
        make("web-password", None, None, "ann", "Deploy NOW", "delivered"), // 1 person
        make(
            "web-oidc",
            Some("sub"),
            None,
            "bob",
            "hello 100% there",
            "delivered",
        ), // 2 person
        make("none", None, None, "ann", "no auth", "uncertain"),            // 3 person
        make(
            "client-local",
            Some("ci"),
            None,
            "ann",
            "from a script",
            "delivered",
        ), // 4 program
        make("client-oidc", Some("sub"), None, "bob", "a_b", "failed"),     // 5 program
        make(
            "client-local",
            Some("ci"),
            Some("zed"),
            "ann",
            "bot to bot",
            "delivered",
        ), // 6 bot
        make(
            "web-password",
            None,
            Some("zed"),
            "bob",
            "label from a person",
            "failed",
        ), // 7 bot
        make(
            "client-local",
            Some("ci"),
            Some("amy"),
            "bob",
            "more",
            "delivered",
        ), // 8 bot
    ];
    for (i, mut r) in rows.into_iter().enumerate() {
        r.ts = format!("2026-12-25T10:00:{:02}.500000000Z", i + 1);
        insert(db, &r).await.unwrap();
    }
}

#[tokio::test]
async fn each_filter_narrows_and_they_join_with_and() {
    let (db, _dir) = db().await;
    mixed(&db).await;
    assert_eq!(
        ids(&db, &with(|q| q.bot = Some("bob".into()))).await,
        [2, 5, 7, 8]
    );
    assert_eq!(
        ids(&db, &with(|q| q.from_bot = Some("zed".into()))).await,
        [6, 7]
    );
    assert_eq!(
        ids(&db, &with(|q| q.state = Some("failed".into()))).await,
        [5, 7]
    );
    assert_eq!(
        ids(&db, &with(|q| q.state = Some("queued".into()))).await,
        Vec::<i64>::new()
    );
    assert_eq!(
        ids(
            &db,
            &with(|q| {
                q.bot = Some("bob".into());
                q.from_bot = Some("zed".into());
                q.state = Some("failed".into());
            })
        )
        .await,
        [7]
    );
    // Exactly: a part of a name is not the name.
    assert!(
        ids(&db, &with(|q| q.bot = Some("an".into())))
            .await
            .is_empty()
    );
    assert!(
        ids(&db, &with(|q| q.from_bot = Some("ze".into())))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn senders_are_told_by_from_bot_and_via_and_a_list_matches_any() {
    let (db, _dir) = db().await;
    mixed(&db).await;
    let by = |kinds: &[Sender]| with(|q| q.senders = kinds.to_vec());
    // A person, also with auth off (`via` none), and no bot label.
    assert_eq!(ids(&db, &by(&[Sender::Person])).await, [1, 2, 3]);
    assert_eq!(ids(&db, &by(&[Sender::Program])).await, [4, 5]);
    // A row with a label is a bot, whatever its via: row 7 came from a browser.
    assert_eq!(ids(&db, &by(&[Sender::Bot])).await, [6, 7, 8]);
    assert_eq!(
        ids(&db, &by(&[Sender::Person, Sender::Bot])).await,
        [1, 2, 3, 6, 7, 8]
    );
    assert_eq!(
        ids(&db, &by(&[Sender::Program, Sender::Bot])).await,
        [4, 5, 6, 7, 8]
    );
    assert_eq!(
        ids(&db, &by(&[Sender::Person, Sender::Program, Sender::Bot])).await,
        (1..=8).collect::<Vec<_>>()
    );
    // The list joins with AND to the other filters.
    let both = with(|q| {
        q.senders = vec![Sender::Person, Sender::Bot];
        q.bot = Some("bob".into());
    });
    assert_eq!(ids(&db, &both).await, [2, 7, 8]);
}

#[tokio::test]
async fn q_is_a_part_of_the_text_ascii_case_blind_and_literal() {
    let (db, _dir) = db().await;
    mixed(&db).await;
    let q = |text: &str| with(|f| f.q = Some(text.into()));
    assert_eq!(ids(&db, &q("deploy")).await, [1]);
    assert_eq!(ids(&db, &q("DEPLOY now")).await, [1]);
    assert_eq!(ids(&db, &q("a script")).await, [4]);
    // `%` and `_` are not wildcards.
    assert_eq!(ids(&db, &q("100%")).await, [2]);
    assert_eq!(ids(&db, &q("%")).await, [2]);
    assert_eq!(ids(&db, &q("a_b")).await, [5]);
    assert!(ids(&db, &q("a?b")).await.is_empty());
    assert!(ids(&db, &q("axb")).await.is_empty());
    // Only ASCII letters fold: `Ä` and `ä` are two letters.
    let (db2, _d) = self::db().await;
    let mut r = row(1);
    r.text = "Ärger ÄRGER".into();
    insert(&*db2, &r).await.unwrap();
    assert_eq!(ids(&db2, &q("ÄRGER")).await, [1]);
    assert_eq!(ids(&db2, &q("Ärger")).await, [1]);
    assert_eq!(ids(&db2, &q("rger")).await, [1]);
    assert_eq!(ids(&db2, &q("ärger")).await, Vec::<i64>::new());
}

#[tokio::test]
async fn since_is_included_and_until_is_not() {
    let (db, _dir) = db().await;
    fill(&db, 5).await; // 10:00:01 .. 10:00:05
    let at = |s: &str| Some(format!("2026-12-25T{s}.000000000Z"));
    assert_eq!(
        ids(&db, &with(|q| q.since = at("10:00:03"))).await,
        [3, 4, 5]
    );
    assert_eq!(ids(&db, &with(|q| q.until = at("10:00:03"))).await, [1, 2]);
    assert_eq!(
        ids(
            &db,
            &with(|q| {
                q.since = at("10:00:02");
                q.until = at("10:00:04");
            })
        )
        .await,
        [2, 3]
    );
    assert!(
        ids(
            &db,
            &with(|q| {
                q.since = at("10:00:04");
                q.until = at("10:00:04");
            })
        )
        .await
        .is_empty()
    );
}

#[tokio::test]
async fn the_epoch_is_one_value_and_the_size_is_in_bytes() {
    let (db, _dir) = db().await;
    let a = epoch(&*db).await.unwrap();
    fill(&db, 3).await;
    assert_eq!(epoch(&*db).await.unwrap(), a, "rows do not change it");
    let size = db_size(&*db).await.unwrap();
    assert!(size > 0 && size % 512 == 0, "{size}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rows_are_readable_in_the_order_of_their_ids_while_many_are_written() {
    let (db, _dir) = db().await;
    // Later rows get earlier times, so that the order of ids is not the order
    // of times: a reader must go by id.
    let clock = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let writers: Vec<_> = (0..8)
        .map(|w| {
            let db = db.clone();
            let clock = Arc::clone(&clock);
            tokio::spawn(async move {
                for i in 0..25 {
                    let tick = clock.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let mut r = row(1);
                    r.ts = format!("2026-12-25T10:00:00.{:09}Z", 999_999 - tick);
                    r.text = format!("w{w}-{i}");
                    insert(&*db, &r).await.unwrap();
                }
            })
        })
        .collect();
    // A reader that only passes `after` while they write: it must see every
    // id once, in order, with nothing behind a row it has passed.
    let reader = {
        let db = db.clone();
        tokio::spawn(async move {
            let mut seen = Vec::new();
            let mut cursor = 0;
            while seen.len() < 200 {
                let p = page(&*db, &query(Direction::After(cursor), 7))
                    .await
                    .unwrap();
                seen.extend(p.rows.iter().map(|r| r.id));
                cursor = p.next;
                tokio::task::yield_now().await;
            }
            seen
        })
    };
    for w in writers {
        w.await.unwrap();
    }
    let seen = reader.await.unwrap();
    assert_eq!(seen, (1..=200).collect::<Vec<i64>>());
    // And each writer's rows are in the order it wrote them.
    let all = page(&*db, &query(Direction::After(0), 1000))
        .await
        .unwrap()
        .rows;
    for w in 0..8 {
        let mine: Vec<_> = all
            .iter()
            .filter_map(|r| r.text.strip_prefix(&format!("w{w}-")))
            .map(|n| n.parse::<u32>().unwrap())
            .collect();
        assert_eq!(mine, (0..25).collect::<Vec<_>>(), "writer {w}");
    }
}
