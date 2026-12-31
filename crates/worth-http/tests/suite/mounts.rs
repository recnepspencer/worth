#[path = "ui/program.rs"]
#[allow(dead_code)]
mod ui_program;

use ui_program::{Json, Order, Stock, Store};
use worth_http::{Error, WorthHttpRouter};
use worth_query_decl::Timestamp;

#[test]
fn only_declared_operations_mount_and_protocol_handlers_get_no_session() {
    let cases = trybuild::TestCases::new();
    cases.compile_fail("tests/suite/ui/foreign.rs");
    cases.compile_fail("tests/suite/ui/mismatched_codec.rs");
    cases.compile_fail("tests/suite/ui/protocol_session.rs");
    cases.compile_fail("tests/suite/ui/field_bearing_media_action.rs");
}

#[test]
fn declared_operations_and_protocol_routes_mount_through_the_public_router() -> Result<(), Error> {
    let mut routes = WorthHttpRouter::<Store>::new();
    routes.query::<Stock, Json>("/items")?;
    routes.action::<Order, Json>("/order", |_, _| Ok(()))?;
    routes.protocol_route(http::Method::POST, "/hook", 16, |head, body, now| {
        let _: (&http::request::Parts, bytes::Bytes, Timestamp) = (head, body.clone(), now);
        Ok(http::Response::new(body))
    })?;
    Ok(())
}
