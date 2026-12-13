//! Declaration refusals, retaining the original dependency errors.
use std::fmt;
use worth_id::{SchemaAspectId, TableId};

#[derive(Debug)]
pub enum Error {
    Value(worth_value::Error),
    Authz(worth_authz::Error),
    UnknownTable(TableId),
    UnknownAspect(SchemaAspectId),
    UnknownRelation(u32),
    Schema(&'static str),
    Naming(&'static str),
}

impl From<worth_value::Error> for Error {
    fn from(error: worth_value::Error) -> Self {
        Self::Value(error)
    }
}

impl From<worth_authz::Error> for Error {
    fn from(error: worth_authz::Error) -> Self {
        Self::Authz(error)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(e) => write!(f, "value: {e}"),
            Self::Authz(e) => write!(f, "authorization: {e}"),
            Self::UnknownTable(t) => write!(
                f,
                "table {} is not declared in the schema; declare it before writing to it",
                t.get()
            ),
            Self::UnknownAspect(a) => write!(
                f,
                "aspect {} is not declared in the schema; declare it on its table first",
                a.get()
            ),
            Self::UnknownRelation(r) => write!(
                f,
                "relation {r} is not declared in the schema; declare it between its tables first"
            ),
            Self::Schema(what) => write!(f, "schema: {what}"),
            Self::Naming(why) => write!(f, "naming: {why}"),
        }
    }
}

impl std::error::Error for Error {}
