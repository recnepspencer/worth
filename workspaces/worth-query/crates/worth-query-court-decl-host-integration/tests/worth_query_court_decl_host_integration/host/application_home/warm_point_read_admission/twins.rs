//! Negative twins for repeated canonical point reads. A warm request that has
//! already served reads gives a missing key and a retired branch exactly the
//! typed outcome a fresh request's cold read gives.

use worth_query_host::facade::application_entry::{
    WorthQueryApplicationRequestExt as _, WorthQueryApplicationRequestQueryDenial,
    WorthQueryApplicationRequestQueryDenialKind,
};
use worth_query_host::facade::primary_graph::WorthQueryApplicationQueryAdmissionDenialKind;
use worth_query_host::facade::product::WorthQueryProductBranch;
use worth_query_host::facade::publication::domain_computation::WorthQueryPublishedApplicationResult;
use worth_query_testkit_host::facade::host::application_entry_current_read as current_read;

type Refusal = (
    WorthQueryApplicationRequestQueryDenialKind,
    Option<WorthQueryApplicationQueryAdmissionDenialKind>,
);
type Outcome = Result<Vec<current_read::schema::IntentQueryResult>, Refusal>;

fn outcome<Q>(
    result: Result<
        WorthQueryPublishedApplicationResult<Q, current_read::schema::IntentQueryResult>,
        WorthQueryApplicationRequestQueryDenial,
    >,
) -> Outcome {
    result
        .map(|result| result.rows().to_vec())
        .map_err(|denial| {
            let admission = match &denial {
                WorthQueryApplicationRequestQueryDenial::Admission(admission) => {
                    Some(admission.kind())
                }
                _ => None,
            };
            (denial.kind(), admission)
        })
}

fn intent(identity: &str) -> current_read::TemporalIntentReadRequest {
    current_read::TemporalIntentReadRequest {
        identity: identity.into(),
    }
}

fn fork(world: &current_read::CourtroomWorld) -> WorthQueryProductBranch {
    let application = &world.application;
    application
        .with_host_advancement(|phase| {
            application
                .branches()
                .fork(application.current_world())
                .components(|components| components.fork_relational().reuse_exact_signal_basis())
                .create(&phase)
                .expect("fork the product")
        })
        .expect("host phase")
}

#[test]
fn warm_point_read_missing_key_and_retired_branch_match_the_cold_outcome() {
    let world = current_read::CourtroomWorld::publish("ready");
    let application = &world.application;
    let scope = current_read::world::request_scope();
    let adapter = current_read::world::admit_identity_adapter(application.installed_schema());
    let principal = current_read::block_on(adapter.authenticate((), &scope)).unwrap();

    // Missing key: a cold read, then the same key on a request whose present
    // key reads are warm, twice.
    let cold_missing = outcome(
        application
            .request(&principal, &scope)
            .query(intent("intent-absent"))
            .execute(),
    );
    let warm = application.request(&principal, &scope);
    let mut served = Vec::new();
    for _ in 0..3 {
        let read = warm
            .query(intent("intent-1"))
            .execute()
            .expect("present key");
        assert_eq!(read.rows()[0].input, "payload");
        served.push(read.rows().to_vec());
    }
    for _ in 0..2 {
        let warm_missing = outcome(warm.query(intent("intent-absent")).execute());
        assert_eq!(warm_missing, cold_missing, "a missing key is typed alike");
    }
    let after = warm
        .query(intent("intent-1"))
        .execute()
        .expect("present key");
    assert_eq!(after.rows(), served[0]);
    assert!(served.iter().all(|rows| *rows == served[0]));

    // Retired branch: warm reads on a fork, then the fork closes. The warm
    // request and a fresh request are refused alike, and the live head reads.
    let branch = fork(&world);
    let on_branch = application.request(&principal, &scope).on_branch(branch);
    for _ in 0..2 {
        let read = on_branch.query(intent("intent-1")).execute();
        assert_eq!(read.expect("fork reads").rows()[0].input, "payload");
    }
    application
        .with_host_advancement(|phase| {
            application
                .on_branch(branch)
                .close(&phase)
                .expect("retire the fork")
        })
        .expect("host phase");
    let cold_retired = outcome(
        application
            .request(&principal, &scope)
            .on_branch(branch)
            .query(intent("intent-1"))
            .execute(),
    );
    assert!(cold_retired.is_err(), "a retired branch serves no read");
    for key in ["intent-1", "intent-absent"] {
        let warm_retired = outcome(on_branch.query(intent(key)).execute());
        assert_eq!(
            warm_retired, cold_retired,
            "a retired branch is typed alike"
        );
    }
    let head = warm.query(intent("intent-1")).execute().expect("live head");
    assert_eq!(head.rows(), served[0]);
}
