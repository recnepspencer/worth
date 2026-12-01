//! A chosen split's successors survive a two-parent commit and fresh readmission.

use worth_execution::{CancellationSource, ExecutionRequest, SerialMemoryBudget, SerialRequest};
use worth_query_host::facade::branches::{
    BranchName, BranchRequestKey, ConflictKind, NamingChange, NamingResolutionPosture,
    ProposeOutcome, RefSpec, SemanticChange,
};

use worth_query_host::facade::storage::PhysicalReclaimBudget;

use super::actions::Change;
use super::reconciliation::{at, birth, cut, edit, part};
use super::*;

#[test]
fn a_reviewed_split_supersedes_the_other_split_and_replays_its_exact_successors() {
    competing_splits("named-competing-splits", 2);
}

#[test]
fn a_reviewed_split_with_identical_discriminators_replays_the_chosen_carriers() {
    competing_splits("named-regenerated-split", 0);
}

fn competing_splits(label: &str, incoming: u64) {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path(label);
    for directory in [None, Some(path.as_path())] {
        let home = open(directory, &clock);
        let agent = home.session(authenticated(&home, &clock));
        let main = agent.branch();
        birth(&agent, main, "parent", "parent");
        let parent = part(&agent, main, "parent").unwrap()[0].name;
        cut(&agent, main, "original");
        let source = cut(&agent, main, "incoming");
        edit(&agent, main, "parent", Change::Split(0));
        edit(&agent, source, "parent", Change::Split(incoming));
        let children = [incoming, incoming + 1].map(|side| format!("parent-{side}"));
        edit(&agent, source, &children[0], Change::Amend(42));

        let mut expected = children
            .each_ref()
            .map(|child| *part(&agent, source, child).unwrap()[0].name.as_bytes());
        expected.sort_unstable();

        reclaim(&home);
        let key = |value| BranchRequestKey::new(value).unwrap();
        let proposed = agent
            .branches()
            .propose_merge(main, at(&agent, main), source, key("review"))
            .unwrap();
        let ProposeOutcome::Conflicted(mut draft) = proposed else {
            panic!("independent splits of a held parent must conflict");
        };
        reclaim(&home);
        let conflict = draft.next_unresolved(&agent).unwrap().unwrap();
        assert_eq!(conflict.conflict().kind(), ConflictKind::NamingConflict);
        let resolution = conflict
            .naming(NamingResolutionPosture::KeepSourceLineage)
            .unwrap();
        draft.resolve_naming(&agent, resolution).unwrap();
        assert!(draft.next_unresolved(&agent).unwrap().is_none());
        let sealed = draft.seal(&agent).map_err(|(_, denial)| denial).unwrap();
        let proposal = sealed
            .submit_proposal(&agent)
            .map_err(|(_, denial)| denial)
            .unwrap();
        let packet = agent.branches().review_packet(proposal.id()).unwrap();
        agent
            .branches()
            .approve_merge(
                main,
                &proposal,
                packet.digest(),
                at(&agent, main),
                key("publish"),
            )
            .unwrap();

        let check = |home: &WorthQueryApplicationHome<PartSchema, PartProgram>| {
            let agent = home.session(authenticated(home, &clock));
            let before = RefSpec::Branch(BranchName::new("original").unwrap());
            let after = RefSpec::History(agent.branches().disclose_head(agent.branch()).unwrap());
            let diff = agent.branches().diff(&before, &after).unwrap();
            let mut observed: Vec<_> = diff
                .changes()
                .iter()
                .filter_map(|change| match change {
                    SemanticChange::Naming {
                        name,
                        change: NamingChange::SplitInto { successors },
                    } if name.digest() == parent.as_bytes() => Some(
                        successors
                            .iter()
                            .map(|name| *name.digest())
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                })
                .collect();
            assert_eq!(observed.pop().as_deref(), Some(expected.as_slice()));
            assert!(observed.is_empty(), "one split is selected");
            assert_eq!(
                part(&agent, agent.branch(), &children[0]).unwrap()[0].value,
                42
            );
            if incoming != 0 {
                for child in ["parent-0", "parent-1"] {
                    assert!(part(&agent, agent.branch(), child).is_err());
                }
            }
        };
        check(&home);
        if let Some(path) = directory {
            discard_directory_derivatives(&home);
            drop(home);
            check(&open(Some(path), &clock));
        }
    }
}

fn reclaim(home: &WorthQueryApplicationHome<PartSchema, PartProgram>) {
    home.runtime()
        .with_host_advancement(|phase| {
            home.primary_graph()
                .try_reclaim_retired_storage(&phase)
                .unwrap();
        })
        .unwrap();
    if home.is_directory() {
        let serial = SerialRequest::from_memory(
            SerialMemoryBudget::new(Some(64 << 20)),
            CancellationSource::new().token(),
            None,
        );
        let execution = ExecutionRequest::serial(&serial);
        home.checkpoint(&execution).unwrap();
        assert!(home
            .storage()
            .reclaim_within_budget(&execution, PhysicalReclaimBudget::new(64, 64 << 20))
            .unwrap()
            .is_some());
    }
}

pub(super) fn discard_directory_derivatives(
    home: &WorthQueryApplicationHome<PartSchema, PartProgram>,
) {
    let serial = SerialRequest::from_memory(
        SerialMemoryBudget::new(Some(64 << 20)),
        CancellationSource::new().token(),
        None,
    );
    let execution = ExecutionRequest::serial(&serial);
    let checkpoint = home.checkpoint(&execution).unwrap().generation();
    assert_eq!(
        home.discard_derived_for_test(&execution).unwrap(),
        checkpoint + 1
    );
}
