//! [`Db`] on a local SQLite file.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};

use crate::db::{Db, DbError, Row, Stmt, Value};

const READERS: usize = 4;
const BUSY_TIMEOUT: Duration = Duration::from_millis(5000);

/// A statement that panics in unit tests, to check what a panic inside a
/// transaction leaves behind.
#[cfg(test)]
const PANIC_SQL: &str = "-- panic";

/// One writer connection and a few read-only ones, in WAL mode (SERVER-2).
pub struct SqliteDb {
    writer: Arc<Mutex<Connection>>,
    readers: Vec<Arc<Mutex<Connection>>>,
    next_reader: AtomicUsize,
}

impl SqliteDb {
    /// Open the database, creating it if absent. Its files are mode 0600.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        make_private(path)?;
        let writer = Connection::open(path).map_err(db_error)?;
        writer.busy_timeout(BUSY_TIMEOUT).map_err(db_error)?;
        writer
            .execute_batch(
                "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
            )
            .map_err(db_error)?;
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let readers = (0..READERS)
            .map(|_| {
                let reader = Connection::open_with_flags(path, flags).map_err(db_error)?;
                reader.busy_timeout(BUSY_TIMEOUT).map_err(db_error)?;
                Ok(Arc::new(Mutex::new(reader)))
            })
            .collect::<Result<_, DbError>>()?;
        Ok(SqliteDb {
            writer: Arc::new(Mutex::new(writer)),
            readers,
            next_reader: AtomicUsize::new(0),
        })
    }

    /// [`Db::query`] on the calling thread, for a caller that is not async.
    pub fn query_blocking(&self, stmt: Stmt) -> Result<Vec<Row>, DbError> {
        run(&lock(self.reader()), stmt)
    }

    /// [`Db::batch`] on the calling thread, for a caller that is not async.
    pub fn batch_blocking(&self, stmts: Vec<Stmt>) -> Result<Vec<Vec<Row>>, DbError> {
        transaction(&mut lock(&self.writer), stmts)
    }

    fn reader(&self) -> &Arc<Mutex<Connection>> {
        let next = self.next_reader.fetch_add(1, Ordering::Relaxed);
        &self.readers[next % self.readers.len()]
    }
}

#[async_trait::async_trait]
impl Db for SqliteDb {
    async fn query(&self, stmt: Stmt) -> Result<Vec<Row>, DbError> {
        let reader = self.reader().clone();
        blocking(move || run(&lock(&reader), stmt)).await
    }

    async fn batch(&self, stmts: Vec<Stmt>) -> Result<Vec<Vec<Row>>, DbError> {
        let writer = self.writer.clone();
        blocking(move || transaction(&mut lock(&writer), stmts)).await
    }
}

fn transaction(writer: &mut Connection, stmts: Vec<Stmt>) -> Result<Vec<Vec<Row>>, DbError> {
    // Dropped without a commit, on an error or a panic, it rolls back.
    let tx = writer
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_error)?;
    let mut out = Vec::with_capacity(stmts.len());
    for stmt in stmts {
        #[cfg(test)]
        assert!(stmt.sql != PANIC_SQL, "test panic inside a transaction");
        out.push(run(&tx, stmt)?);
    }
    tx.commit().map_err(db_error)?;
    Ok(out)
}

/// SQLite gives the `-wal` and `-shm` files the mode of the database, so only
/// the database needs setting, before the first connection.
fn make_private(path: &Path) -> Result<(), DbError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let failed = |e: std::io::Error| DbError::Other(format!("{}: {e}", path.display()));
        // An existing file is not opened here: closing a second descriptor
        // would drop the locks another connection in this process holds.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
        {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(failed(e)),
            _ => {}
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut file = path.as_os_str().to_owned();
            file.push(suffix);
            let file = PathBuf::from(file);
            match std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(failed(e)),
                _ => {}
            }
        }
    }
    Ok(())
}

/// A panic in an earlier call leaves no half-done work, so the connection is
/// still good.
fn lock(connection: &Mutex<Connection>) -> MutexGuard<'_, Connection> {
    connection.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, DbError> + Send + 'static,
) -> Result<T, DbError> {
    tokio::task::spawn_blocking(call)
        .await
        .unwrap_or_else(|e| Err(DbError::Other(format!("database call failed: {e}"))))
}

fn run(connection: &Connection, stmt: Stmt) -> Result<Vec<Row>, DbError> {
    let mut prepared = connection.prepare(&stmt.sql).map_err(db_error)?;
    let args = stmt.args.into_iter().map(|value| match value {
        Value::Null => SqlValue::Null,
        Value::Int(v) => SqlValue::Integer(v),
        Value::Real(v) => SqlValue::Real(v),
        Value::Text(v) => SqlValue::Text(v),
        Value::Blob(v) => SqlValue::Blob(v),
    });
    let mut rows = prepared
        .query(rusqlite::params_from_iter(args))
        .map_err(db_error)?;
    let mut columns: Option<Arc<[String]>> = None;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(db_error)? {
        let columns = columns.get_or_insert_with(|| {
            let names = row.as_ref().column_names();
            names.into_iter().map(String::from).collect()
        });
        let values = columns
            .iter()
            .enumerate()
            .map(|(i, name)| {
                Ok(match row.get_ref(i).map_err(db_error)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(v) => Value::Int(v),
                    ValueRef::Real(v) => Value::Real(v),
                    ValueRef::Text(v) => Value::Text(
                        std::str::from_utf8(v)
                            .map_err(|_| DbError::Column(format!("{name}: not valid UTF-8")))?
                            .to_owned(),
                    ),
                    ValueRef::Blob(v) => Value::Blob(v.to_vec()),
                })
            })
            .collect::<Result<_, DbError>>()?;
        out.push(Row::new(columns.clone(), values));
    }
    Ok(out)
}

fn db_error(error: rusqlite::Error) -> DbError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => DbError::Busy,
        Some(ErrorCode::ConstraintViolation) => DbError::Constraint(error.to_string()),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase) => {
            DbError::Corrupt(error.to_string())
        }
        _ => DbError::Other(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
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
}
