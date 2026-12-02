//! A subject capability reaches its request from a company grant through the
//! request's own birth edge. Its evidence rests on that edge, never on the
//! company's other members: requests born beside it add no reads to the
//! decision, so they cannot move it.
use crate::time::controlled_at;
use worth_query_host::facade::{admission::authenticated_principal::*, primary_graph::*};

use super::birth::birth_in;
use super::disclosure::RequestSubject;
use super::program::{owner, Caller};
use super::schema::OwnerBinding;
use super::subject_control::{AdvanceCapability, AdvanceOp};
use super::workflow::{open_home, publish, WorkflowHome};
use super::{at, COMPANY};

/// The Relational work the owner's admission to advance `request` reads.
fn evidence(
    home: &WorkflowHome,
    caller: &Caller,
    request: u64,
) -> impl PartialEq + std::fmt::Debug {
    let app = home.primary_graph();
    app.with_application_advancement(&caller.scope, |phase| {
        let selected = app.on_branch(app.current_world()).select(&phase).unwrap();
        let binding = app
            .installed_schema()
            .principal_binding(OwnerBinding::reference())
            .unwrap();
        let resolved = selected
            .resolve_authenticated_principal(
                &phase,
                &binding,
                &caller.principal,
                &caller.scope,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .unwrap();
        let capability = app
            .installed_schema()
            .capability(AdvanceCapability::reference(), AdvanceOp::reference())
            .unwrap();
        let subject = RequestSubject {
            company: COMPANY.to_owned(),
            request,
        };
        selected
            .admit_capability_access(&phase, &resolved, &capability, subject, &caller.scope)
            .unwrap_or_else(|denial| panic!("the company grant reaches the request: {denial:?}"))
            .relational_counters()
    })
    .unwrap()
}

#[test]
fn a_subject_capability_reads_its_request_not_the_requests_born_beside_it() {
    let (home, _signing) = open_home(controlled_at(at(2026, 12, 2, 9, 0)), None);
    let caller = owner(home.primary_graph().installed_schema());
    let v1 = publish(&home, &caller, 1, None);
    birth_in(&home, &v1, &caller, COMPANY, 501);
    let alone = evidence(&home, &caller, 501);
    for sibling in 502..506 {
        birth_in(&home, &v1, &caller, COMPANY, sibling);
    }
    assert_eq!(evidence(&home, &caller, 501), alone);
}
