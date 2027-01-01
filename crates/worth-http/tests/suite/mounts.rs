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
    routes.action::<Order, Json>("/order")?;
    routes.protocol_route(http::Method::POST, "/hook", 16, |head, body, now| {
        let _: (&http::request::Parts, bytes::Bytes, Timestamp) = (head, body.clone(), now);
        Ok(http::Response::new(body))
    })?;
    Ok(())
}

const APPROVAL: worth_query_decl::QuorumExpr = worth_query_decl::QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: worth_query_decl::Ability::Approve,
    distinct_from_authors: true,
};

#[worth_query_host::action(
    name = "mount.verify",
    writes(ui_program::Item),
    fresh_auth(max_age_secs = 60, single_use)
)]
pub fn verify(
    _draft: &mut worth_query_host::Draft<'_, Protected, Verify>,
) -> Result<(), worth_query_host::Error> {
    Ok(())
}
#[worth_query_host::action(name = "mount.publish", writes(ui_program::Item), branch_quorum = APPROVAL)]
pub fn publish(
    _draft: &mut worth_query_host::Draft<'_, Protected, Publish>,
) -> Result<(), worth_query_host::Error> {
    Ok(())
}
impl worth_http::ActionCodec<Verify> for Json {
    type Output = ();
}
impl worth_http::ActionCodec<Publish> for Json {
    type Output = ();
}

worth_query_decl::worth_program! {
    pub struct Protected;
    name: "protected",
    declare: [ui_program::Item, Stock, Verify, Publish],
    authorization: worth_query_decl::BranchAuthorization::all_from(worth_query_decl::RebacPolicy::new())
}

#[test]
fn unservable_step_up_and_quorum_actions_are_refused_before_mounting() {
    let mut routes = WorthHttpRouter::<Protected>::new();
    let fresh = routes.action::<Verify, Json>("/verify");
    let quorum = routes.conditional_action::<Publish, Json, Stock, Json>("/publish", |_| Stock);
    assert!(matches!(fresh, Err(Error::Configuration)), "{fresh:?}");
    assert!(matches!(quorum, Err(Error::Configuration)), "{quorum:?}");
}
