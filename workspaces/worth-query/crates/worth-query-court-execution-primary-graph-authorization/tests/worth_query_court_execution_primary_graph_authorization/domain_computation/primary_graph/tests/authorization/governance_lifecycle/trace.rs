use super::*;
use serde_json::json;
use worth_foundational::facade::AspectValue;
use worth_query_execution::facade::domain_computation::WorthQueryElevationClosureKind;

#[test]
fn closed_review_can_commit_after_the_elevation_window_expires() {
    review_after_expiry();
}

pub(super) fn emit_governance_trace(command_landings: [bool; 2]) {
    let Some(destination) = std::env::var_os("WORTH_GOVERNANCE_LIFECYCLE_TRACE") else {
        return;
    };
    let mut states = review_after_expiry();
    for (kind, landed) in ["delegation", "revocation"]
        .into_iter()
        .zip(command_landings)
    {
        assert!(landed);
        states.push(record(
            kind,
            None,
            capability_commands::TRUSTED_SECONDS,
            "",
            Observation::Landed,
        ));
    }
    let trace = json!({
        "vars": ["kind", "window", "trustedSeconds", "closure", "entrance", "outcome", "predecessorReturned"],
        "states": states,
    });
    std::fs::write(destination, serde_json::to_vec_pretty(&trace).unwrap()).unwrap();
}

fn review_after_expiry() -> Vec<serde_json::Value> {
    let (mut world, request, requested) =
        approval_transition::requested_world(CapabilityElevationScenario::Active);
    let issued = seconds(requested.issued_at());
    let expires = seconds(requested.expires_at());
    let identity = requested.elevation_identity().clone();
    let materialize_approval = |world: &World, requested| {
        world
            .application
            .with_application_advancement(&request, |phase| {
                approval_transition::materialize_exact_approval(
                    &phase.test_host_request_for_test(),
                    world,
                    &request,
                    requested,
                )
            })
            .unwrap()
    };
    let foreign = materialize_approval(&world, requested);
    let refused = commit(&mut world, foreign, Case::ForeignSeal);
    let WorthQueryElevationApprovalOutcome::Denied(denial, predecessor) = refused else {
        panic!("a foreign installation must return the approval predecessor: {refused:?}");
    };
    assert_denial(Case::ForeignSeal, denial);
    assert_eq!(predecessor.elevation_identity(), &identity);
    let approval = materialize_approval(&world, predecessor);
    let WorthQueryElevationApprovalOutcome::Approved(approved) = world
        .application
        .compare_and_commit_governance(approval, idempotency(222, 222))
    else {
        panic!("the requested elevation must advance to approved");
    };

    let mandatory = terminal_lifecycle_support::close_exact(&world, &request, approved);
    assert_eq!(
        mandatory.closure_kind(),
        WorthQueryElevationClosureKind::Revoked
    );
    let closed = seconds(mandatory.closed_at());
    let review = mandatory.review();

    let program = world
        .application
        .with_application_advancement(&request, |phase| {
            terminal_lifecycle_support::materialize_review(
                &phase.test_host_request_for_test(),
                &world,
                &request,
                mandatory,
            )
        })
        .unwrap();
    let commit_at = expires + 1;
    world.authorization_time.hold(time(commit_at));
    let outcome = world
        .application
        .compare_and_commit_governance(program, idempotency(223, 223));
    let WorthQueryMandatoryReviewOutcome::Reviewed(reviewed) = outcome else {
        panic!("closure authorizes review beyond expiry: {outcome:?}");
    };
    assert_eq!(reviewed.review(), review);
    assert!(seconds(reviewed.reviewed_at()) < expires);

    let window = Some((issued, expires));
    vec![
        record("", window, issued, "", Observation::Initial),
        record("request", window, issued, "", Observation::Landed),
        record(
            "approval",
            window,
            issued,
            "",
            Observation::ForeignSealReturned,
        ),
        record("approval", window, issued, "", Observation::Landed),
        record("close", window, closed, "revoked", Observation::Landed),
        record("review", window, commit_at, "revoked", Observation::Landed),
    ]
}

fn seconds(value: &AspectValue) -> u64 {
    let AspectValue::UInt64(seconds) = value else {
        panic!("the installed governance clock uses seconds");
    };
    *seconds
}

enum Observation {
    Initial,
    Landed,
    ForeignSealReturned,
}

fn record(
    kind: &str,
    window: Option<(u64, u64)>,
    now: u64,
    closure: &str,
    observation: Observation,
) -> serde_json::Value {
    let (entrance, outcome, predecessor_returned) = match observation {
        Observation::Initial => ("", "", false),
        Observation::Landed => ("direct", "landed", false),
        Observation::ForeignSealReturned => ("foreign installation", "program mismatch", true),
    };
    json!({
        "kind": kind,
        "window": window.map_or_else(Vec::new, |(issued, expires)| {
            [issued, expires].map(|bound| json!({"#bigint": bound.to_string()})).to_vec()
        }),
        "trustedSeconds": {"#bigint": now.to_string()},
        "closure": closure,
        "entrance": entrance,
        "outcome": outcome,
        "predecessorReturned": predecessor_returned,
    })
}
