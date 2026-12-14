mod program;
use program::*;
use worth_http::{Error, WorthHttpRouter};
use worth_query_host::Session;

fn hook(_: &http::request::Parts, body: bytes::Bytes, _: &Session<Store>) -> Reply {
    Ok(http::Response::new(body))
}

type Reply = Result<http::Response<bytes::Bytes>, Error>;

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    routes.protocol_route(http::Method::POST, "/hook", 16, hook)?;
    Ok(())
}
