use super::*;

#[tokio::test]
async fn a_panic_inside_a_transaction_writes_nothing_and_the_next_batch_works() {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteDb::open(&dir.path().join("t.db")).unwrap();
    db.batch(vec![Stmt::new("CREATE TABLE t (v INTEGER)")])
        .await
        .unwrap();
    let insert = |v: i64| Stmt::new("INSERT INTO t VALUES (?)").bind(v);

    let err = db
        .batch(vec![insert(1), Stmt::new(PANIC_SQL)])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("panic"), "{err}");

    db.batch(vec![insert(2)]).await.unwrap();
    let rows = db.query(Stmt::new("SELECT v FROM t")).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].int("v").unwrap(), 2);
}
