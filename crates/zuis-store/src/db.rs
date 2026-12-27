//! The seam. Nothing here names a database engine, so another backend can
//! implement [`Db`] without any caller changing.

use std::sync::Arc;

/// A bound parameter or a column value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl From<i64> for Value {
    fn from(v: i64) -> Self {
        Value::Int(v)
    }
}

impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Real(v)
    }
}

impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_owned())
    }
}

impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}

impl From<Vec<u8>> for Value {
    fn from(v: Vec<u8>) -> Self {
        Value::Blob(v)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map_or(Value::Null, Into::into)
    }
}

/// One SQL statement and its parameters. Never build the SQL from user text.
#[derive(Debug, Clone)]
pub struct Stmt {
    pub sql: String,
    pub args: Vec<Value>,
}

impl Stmt {
    pub fn new(sql: impl Into<String>) -> Self {
        Stmt {
            sql: sql.into(),
            args: Vec::new(),
        }
    }

    /// Bind the next `?` in the statement.
    pub fn bind(mut self, v: impl Into<Value>) -> Self {
        self.args.push(v.into());
        self
    }
}

/// One result row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    columns: Arc<[String]>,
    values: Vec<Value>,
}

impl Row {
    /// For [`Db`] implementations. `values` is in the order of `columns`.
    pub fn new(columns: Arc<[String]>, values: Vec<Value>) -> Self {
        Row { columns, values }
    }

    pub fn get(&self, column: &str) -> Result<&Value, DbError> {
        self.columns
            .iter()
            .position(|c| c == column)
            .and_then(|i| self.values.get(i))
            .ok_or_else(|| DbError::Column(format!("{column}: no such column")))
    }

    pub fn int(&self, column: &str) -> Result<i64, DbError> {
        match self.get(column)? {
            Value::Int(v) => Ok(*v),
            _ => Err(DbError::Column(format!("{column}: not an integer"))),
        }
    }

    pub fn opt_int(&self, column: &str) -> Result<Option<i64>, DbError> {
        match self.get(column)? {
            Value::Int(v) => Ok(Some(*v)),
            Value::Null => Ok(None),
            _ => Err(DbError::Column(format!("{column}: not an integer"))),
        }
    }

    pub fn opt_text(&self, column: &str) -> Result<Option<&str>, DbError> {
        match self.get(column)? {
            Value::Text(v) => Ok(Some(v)),
            Value::Null => Ok(None),
            _ => Err(DbError::Column(format!("{column}: not text"))),
        }
    }

    pub fn text(&self, column: &str) -> Result<&str, DbError> {
        self.opt_text(column)?
            .ok_or_else(|| DbError::Column(format!("{column}: is null")))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database is busy")]
    Busy,
    #[error("constraint failed: {0}")]
    Constraint(String),
    /// The file holds something other than the schema of this build (@ref SERVER-2).
    #[error("{0}")]
    Schema(String),
    #[error("column {0}")]
    Column(String),
    /// The database file is damaged.
    #[error("database is damaged: {0}")]
    Corrupt(String),
    #[error("{0}")]
    Other(String),
}

#[async_trait::async_trait]
pub trait Db: Send + Sync {
    /// Run one statement that only reads.
    async fn query(&self, stmt: Stmt) -> Result<Vec<Row>, DbError>;

    /// Run statements in one transaction and return the rows of each. Either
    /// all of them apply or none does.
    async fn batch(&self, stmts: Vec<Stmt>) -> Result<Vec<Vec<Row>>, DbError>;
}
