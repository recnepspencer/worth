//! The one refusal type of the developer tools.

use std::fmt;

/// Why a developer-tools operation refused.
#[derive(Debug)]
pub enum Error {
    Audit(&'static str, AuditLocation),
    /// The home's front door refused.
    Host(Box<worth_query_host::Error>),
    /// The store refused while an offline command read it.
    Store(Box<worth_store::Error>),
    /// The operating system refused to read `path`.
    Io {
        path: String,
        detail: String,
    },
    /// `path` holds no WORTH store: it has no manifest.
    NotAStore {
        path: String,
    },
    /// A command line the CLI does not accept.
    Usage(String),
    /// A provider check could not run: the bench, the caller's closures or
    /// the home behind them failed, which says nothing about the provider.
    Unchecked(String),
    /// A lock inside the tools was poisoned by a panic.
    Poisoned,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Audit(reason, location) => write!(f, "audit refused at {location}: {reason}"),
            Self::Host(error) => write!(f, "host: {error}"),
            Self::Store(error) => write!(f, "store: {error}"),
            Self::Io { path, detail } => write!(f, "cannot read `{path}`: {detail}"),
            Self::NotAStore { path } => {
                write!(
                    f,
                    "`{path}` holds no WORTH store manifest; point at a home's directory"
                )
            }
            Self::Usage(message) => f.write_str(message),
            Self::Unchecked(reason) => write!(f, "provider check could not run: {reason}"),
            Self::Poisoned => f.write_str("a developer-tools lock was poisoned by a panic"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Host(error) = self {
            return Some(error.as_ref());
        }
        if let Self::Store(error) = self {
            return Some(error.as_ref());
        }
        None
    }
}

impl From<worth_query_host::Error> for Error {
    fn from(error: worth_query_host::Error) -> Self {
        Self::Host(Box::new(error))
    }
}

impl From<worth_store::Error> for Error {
    fn from(error: worth_store::Error) -> Self {
        Self::Store(Box::new(error))
    }
}

impl<T> From<std::sync::PoisonError<T>> for Error {
    fn from(_: std::sync::PoisonError<T>) -> Self {
        Self::Poisoned
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditLocation {
    Package,
    Anchor(u64),
    Range { after: u64 },
    Record(u64),
}
impl fmt::Display for AuditLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package => f.write_str("package"),
            Self::Anchor(serial) => write!(f, "anchor {serial}"),
            Self::Range { after } => write!(f, "range after LSN {after}"),
            Self::Record(lsn) => write!(f, "record LSN {lsn}"),
        }
    }
}
