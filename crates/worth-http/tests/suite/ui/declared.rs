mod program;
use program::*;
use worth_http::{Error, WorthHttpRouter};
use worth_query_host::Timestamp;

fn main() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    routes.query::<Stock, Json>("/items")?;
    routes.action::<Order, Json>("/order", |_, _| Ok(()))?;
    routes.protocol_route(http::Method::POST, "/hook", 16, |head, body, now| {
        let _: (&http::request::Parts, bytes::Bytes, Timestamp) = (head, body.clone(), now);
        Ok(http::Response::new(body))
    })?;
    Ok(())
}
