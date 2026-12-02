//! A refused or failing producer leaves the settlement entirely unpublished.
use super::*;

fn first(settled: &Settled) -> Writer {
    Writer::Birth {
        source: settled.carried[0],
        key: "output-a",
        dependency: [7; 32],
    }
}

#[test]
fn a_failing_or_refused_second_producer_publishes_nothing() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let second = settled.carried[1];
    let before = settled.world.basis();
    let retained_before = settled.world.runtime.retention().active_snapshot_count();
    let failing = settled
        .settle(
            execution,
            vec![
                first(&settled),
                Writer::FailingBirth {
                    source: second,
                    key: "output-b",
                },
            ],
        )
        .expect_err("a producer write that cannot apply fails the settlement");
    assert!(
        matches!(failing, TransactionCommitError::Conflict { .. }),
        "{failing:?}"
    );
    let refused = settled
        .settle(
            execution,
            vec![
                first(&settled),
                Writer::ForeignBirth {
                    source: second,
                    key: "output-b",
                },
            ],
        )
        .unwrap_err();
    require_refusal(refused, Cause::ForeignCoupledOwner);
    assert_eq!(settled.world.basis(), before, "no commit and no record");
    assert_eq!(
        settled.world.runtime.retention().active_snapshot_count(),
        retained_before,
        "a refused settlement releases every candidate read snapshot",
    );
    for source in settled.carried {
        assert!(settled.absent(execution, source), "no output of {source:?}");
    }

    // Neither attempt kept a carried identity or a reservation: the same
    // settlement then publishes both outputs in one commit.
    let proposal = settled
        .settle(
            execution,
            vec![
                first(&settled),
                Writer::Birth {
                    source: second,
                    key: "output-b",
                    dependency: [8; 32],
                },
            ],
        )
        .unwrap();
    let result = settled.world.publish(execution, proposal);
    assert_eq!(
        result.semantic_result().receipt().parents.as_slice(),
        [before.observation().commit_id().unwrap()]
    );
    assert_eq!(
        result
            .required_output_publications(&settled.world.installed, execution)
            .count(),
        2
    );
    release_test_commit_snapshot(&settled.world.runtime, &result);
}

#[test]
fn a_producer_suffix_outside_its_custody_refuses_at_the_pipeline_fence() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let before = settled.world.basis();
    // The Birth of a carried source's output deletes a member of the unnamed
    // carrier's output. The settlement's roster does not claim that output,
    // so the publication pipeline's ownership fence refuses it.
    let member = settled.unrelated.members().next().unwrap().3;
    let proposal = settled
        .settle(
            execution,
            vec![Writer::Trespassing {
                source: settled.carried[0],
                key: "output-a",
                member,
            }],
        )
        .expect("the per-source roster does not claim the unnamed output");
    let error = settled
        .world
        .runtime
        .prepare_validated_proposal(execution, proposal)
        .expect_err("a producer may not delete another output's member");
    let TransactionCommitError::Publication { error, .. } = error else {
        panic!("typed Native custody refusal: {error:?}")
    };
    assert!(
        matches!(
            error.authored_retirement_refusal(),
            Some(Cause::OwnedPublicationRequiresCascade { owner, .. })
                if owner == settled.world.carrier
        ),
        "{error:?}"
    );
    assert_eq!(settled.world.basis(), before);
    assert!(settled
        .current(execution, settled.world.carrier)
        .unwrap()
        .same_origin(&settled.unrelated));
}
