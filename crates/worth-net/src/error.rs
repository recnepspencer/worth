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
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}
