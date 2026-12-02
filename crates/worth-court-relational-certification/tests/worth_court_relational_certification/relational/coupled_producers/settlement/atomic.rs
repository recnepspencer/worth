//! A settlement's producer outputs publish in its one commit, and only theirs.
use super::*;

fn writers(settled: &Settled) -> Vec<Writer> {
    vec![
        Writer::Birth {
            source: settled.carried[0],
            key: "output-a",
            dependency: [7; 32],
        },
        Writer::Birth {
            source: settled.carried[1],
            key: "output-b",
            dependency: [8; 32],
        },
        Writer::Preserve {
            dependency: [9; 32],
        },
    ]
}

#[test]
fn a_settlement_publishes_every_coupled_output_in_its_one_commit() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let before = settled.world.basis().observation().commit_id().unwrap();
    let proposal = settled.settle(execution, writers(&settled)).unwrap();
    assert_eq!(proposal.coupled_participants().count(), 3);
    let result = settled.world.publish(execution, proposal);
    let receipt = result.semantic_result().receipt().clone();
    assert_eq!(receipt.parents.as_slice(), [before], "one commit on main");
    assert_eq!(
        settled.world.basis().observation().commit_id(),
        Some(receipt.commit_id)
    );
    let mut changed = changed_entities(&result);
    changed.sort();
    for carried in settled.carried {
        assert!(changed.contains(&carried), "carried identity {carried:?}");
    }

    let origins = result
        .required_output_publications(&settled.world.installed, execution)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut anchored = origins
        .iter()
        .map(|origin| {
            let (commit, slot) = origin.authority().publication_coordinate();
            assert_eq!(commit, receipt.commit_id.0, "anchored at the merge");
            assert_eq!(origin.producer(), OWNED);
            (origin.meaning().source_scope, slot)
        })
        .collect::<Vec<_>>();
    anchored.sort();
    let mut sources = settled.sources();
    sources.sort();
    assert_eq!(
        anchored
            .iter()
            .map(|(source, _)| *source)
            .collect::<Vec<_>>(),
        sources
    );
    let mut slots = anchored.iter().map(|(_, slot)| *slot).collect::<Vec<_>>();
    slots.sort();
    slots.dedup();
    assert_eq!(slots.len(), 3, "one settlement identity per output");
    release_test_commit_snapshot(&settled.world.runtime, &result);

    // The head's own route reads agree: each named source's output is the
    // merge's, and the unnamed source's output is the one it had.
    for source in settled.sources() {
        let current = settled.current(execution, source).unwrap();
        assert_eq!(
            current.authority().publication_coordinate().0,
            receipt.commit_id.0
        );
    }
    let carrier = settled.current(execution, settled.world.carrier).unwrap();
    assert!(carrier.same_origin(&settled.unrelated));
}

#[test]
fn a_settlement_requires_no_current_owner_and_admits_only_named_sources() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let owners = settled.owners(execution, &settled.sources());
    assert_eq!(owners.required_owner_count(), 0);

    // The prior output of `source` need not republish: a Birth on one carried
    // source alone settles, and the unnamed output stays as it was.
    let before = settled.world.basis();
    let error = settled
        .settle(execution, vec![Writer::PreserveUnrelated])
        .unwrap_err();
    require_refusal(error, Cause::ExtraCoupledOwner);
    assert_eq!(
        settled.world.basis(),
        before,
        "an unnamed source writes nothing"
    );

    let proposal = settled
        .settle(
            execution,
            vec![Writer::Birth {
                source: settled.carried[0],
                key: "output-a",
                dependency: [7; 32],
            }],
        )
        .unwrap();
    let result = settled.world.publish(execution, proposal);
    let origins = result
        .required_output_publications(&settled.world.installed, execution)
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].meaning().source_scope, settled.carried[0]);
    release_test_commit_snapshot(&settled.world.runtime, &result);
    assert!(settled
        .current(execution, settled.world.source)
        .unwrap()
        .same_origin(&settled.prior));
    assert!(settled
        .current(execution, settled.world.carrier)
        .unwrap()
        .same_origin(&settled.unrelated));
    assert!(settled.current(execution, settled.carried[1]).is_none());
}

/// The checkpoint carries the settlement's coupled outputs. WAL replay is not
/// the oracle here: it already refuses this world's earlier owned-output
/// Birth commit (`ReplayEvidenceRemaining`), before any settlement.
#[test]
fn a_reopened_settlement_keeps_every_output_anchored_at_its_commit() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    let proposal = settled.settle(execution, writers(&settled)).unwrap();
    let result = settled.world.publish(execution, proposal);
    let commit = result.semantic_result().receipt().commit_id;
    release_test_commit_snapshot(&settled.world.runtime, &result);
    let (reopened, installed) = super::super::cold::reopen(&settled.world, execution, true);
    let basis = reopened
        .observe_branch(&reopened.main_branch_identity())
        .unwrap()
        .1;
    assert_eq!(basis.observation().commit_id(), Some(commit));
    let current = |source| {
        reopened
            .readmit_current_owned_output_successor(
                execution,
                &installed,
                &basis,
                OWNED,
                &settled.meaning(source),
            )
            .unwrap()
            .expect("a current output")
            .authority()
            .publication_coordinate()
    };
    let mut slots = settled
        .sources()
        .into_iter()
        .map(|source| {
            let (anchor, slot) = current(source);
            assert_eq!(anchor, commit.0);
            slot
        })
        .collect::<Vec<_>>();
    slots.sort();
    slots.dedup();
    assert_eq!(slots.len(), 3);
    assert_eq!(
        current(settled.world.carrier),
        settled.unrelated.authority().publication_coordinate()
    );
}

#[test]
fn a_settlement_naming_only_carried_sources_publishes_their_outputs() {
    let host = request();
    let execution = &ExecutionRequest::serial(&host);
    let settled = Settled::new(execution);
    // Neither named source is live at main's head: no current owner exists.
    let carried = settled.carried;
    let proposal = settled
        .settle_named(
            execution,
            &carried,
            writers(&settled).into_iter().take(2).collect(),
        )
        .unwrap();
    assert_eq!(proposal.coupled_participants().count(), 2);
    let result = settled.world.publish(execution, proposal);
    let commit = result.semantic_result().receipt().commit_id;
    release_test_commit_snapshot(&settled.world.runtime, &result);
    for source in carried {
        let current = settled.current(execution, source).unwrap();
        assert_eq!(current.authority().publication_coordinate().0, commit.0);
    }
    let edited = settled.current(execution, settled.world.source).unwrap();
    assert!(
        edited.same_origin(&settled.prior),
        "an unnamed source keeps its output"
    );
}
