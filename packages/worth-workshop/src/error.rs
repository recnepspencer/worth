//! Why a desk call refused: the refusal of the facade that refused it.
use std::fmt;

/// A refusal from the home, the jobs host, the identity provider or the
/// HTTP front door, or of the desk's own precondition.
#[derive(Debug)]
pub enum Error {
    Home(Box<worth::prelude::Error>),
    Jobs(Box<worth::worker::Error>),
    Identity(Box<worth::platform::sso::Error>),
    Http(Box<worth::http::Error>),
    /// A value does not encode, or a reply does not parse.
    Wire(&'static str),
    /// No order with this number was ever drafted.
    UnknownOrder(u64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(e) => write!(f, "the home refused: {e}"),
            Self::Jobs(e) => write!(f, "the jobs host refused: {e}"),
            Self::Identity(e) => write!(f, "the identity provider refused: {e}"),
            Self::Http(e) => write!(f, "the front door refused: {e}"),
            Self::Wire(what) => write!(f, "{what}"),
            Self::UnknownOrder(number) => write!(f, "no order {number} was drafted"),
        }
    }
}

impl std::error::Error for Error {}

impl From<worth::prelude::Error> for Error {
    fn from(error: worth::prelude::Error) -> Self {
        Self::Home(Box::new(error))
    }
}

impl From<worth::worker::Error> for Error {
    fn from(error: worth::worker::Error) -> Self {
        Self::Jobs(Box::new(error))
    }
}

impl From<worth::platform::sso::Error> for Error {
    fn from(error: worth::platform::sso::Error) -> Self {
        Self::Identity(Box::new(error))
    }
}

impl From<worth::http::Error> for Error {
    fn from(error: worth::http::Error) -> Self {
        Self::Http(Box::new(error))
    }
}

impl From<worth::ops::ValueError> for Error {
    fn from(_: worth::ops::ValueError) -> Self {
        Self::Wire("a value does not encode")
    }
}

impl From<worth::prelude::DeclarationError> for Error {
    fn from(_: worth::prelude::DeclarationError) -> Self {
        Self::Wire("a declared value is out of bounds")
    }
}
