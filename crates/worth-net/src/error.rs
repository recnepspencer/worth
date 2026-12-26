#[derive(Debug)]
pub enum Error {
    Host(worth_query_host::Error),
    Edge(worth_http::Error),
    Configuration,
    Unauthorized,
    Invalid,
    TooLarge,
    Busy,
    Transport,
    Draining,
}
impl From<worth_http::Error> for Error {
    fn from(e: worth_http::Error) -> Self {
        // The refusals both edges raise alike keep one name here.
        if let worth_http::Error::Host(e) = e {
            Self::Host(e)
        } else if matches!(e, worth_http::Error::Unauthorized) {
            Self::Unauthorized
        } else {
            Self::Edge(e)
        }
    }
}
impl From<worth_query_host::Error> for Error {
    fn from(e: worth_query_host::Error) -> Self {
        Self::Host(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Host(error) => write!(f, "host refused: {error}"),
            Self::Edge(error) => write!(f, "edge transport refused: {error}"),
            Self::Configuration => f.write_str("invalid network configuration"),
            Self::Unauthorized => f.write_str("peer authentication refused"),
            Self::Invalid => f.write_str("invalid network frame or request"),
            Self::TooLarge => f.write_str("network payload exceeds limit"),
            Self::Busy => f.write_str("network peer is busy; retry later"),
            Self::Transport => f.write_str("network transport failure"),
            Self::Draining => f.write_str("network server is draining"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Self::Host(error) = self {
            return Some(error);
        }
        if let Self::Edge(error) = self {
            return Some(error);
        }
        None
    }
}
