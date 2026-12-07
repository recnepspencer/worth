//! Fresh settlement replaces a producer's links in the commit that keeps its nodes.
pub(super) mod actions;
mod coupled_merge;
mod coupled_merge_attribution;
pub(super) mod producer;
pub(super) mod program;
pub(super) mod readings;
pub(super) mod schema;
mod standalone;
mod unowned_output;

use std::path::Path;

use actions::{EditGraph, Inspect};
use producer::NodeDemand;
use program::{GraphProgram, NodeGraph};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    application_entry::WorthQueryApplicationOutputDemandProgress as Progress,
    branches::{BranchName, MergeOutcome, PreviewOutcome},
    primary_graph::{HandlerExecutionDenial, HandlerFailure, WorthQueryOperationBodyDenial},
    WorthQueryHomeCloseOptions,
};

type Failure = HandlerFailure<WorthQueryOperationBodyDenial>;

fn execution(cause: impl std::error::Error + Send + Sync + 'static) -> Failure {
    HandlerFailure::Execution(HandlerExecutionDenial::new(cause))
}

#[test]
fn fresh_settlement_replaces_owned_links_while_keyed_nodes_survive() {
    for directory in [
        None,
        Some(super::test_directory::TestDirectory::new("fresh-relations")),
    ] {
        let path = directory.as_ref().map(|dir| dir.path());
        let clock = WorthQueryAdmissionClock::system();
        let home = program::open(path, &clock);
        let session = home.local_session(program::local_owner(), &clock).unwrap();
        settle(&home, &session);
        let initial = session.run(Inspect { graph: 1 }).unwrap().into_result();
        let [a, b, c] = initial.nodes;
        assert!(a != b && b != c && a != c);
        assert_eq!(initial.links.len(), 2);
        assert!(initial.links.contains(&(a, b)));
        assert!(initial.links.contains(&(b, c)));
        let [annotation] = initial.annotation.as_slice() else {
            panic!("the initial producer emits one annotation");
        };
        assert_eq!(annotation.endpoints, (c, a));

        let main = session.branch();
        let branches = session.branches();
        let head = || branches.observe(main).unwrap().revision();
        let side = branches
            .create_branch(main, &BranchName::new("side").unwrap(), head())
            .unwrap()
            .branch();
        session
            .run(EditGraph {
                graph: 1,
                left: true,
                value: 1,
                add_link: false,
            })
            .unwrap();
        session
            .clone()
            .on_branch(side)
            .run(EditGraph {
                graph: 1,
                left: false,
                value: 1,
                add_link: false,
            })
            .unwrap();
        let before = head();
        let preview = match branches.preview_merge(main, side) {
            Ok(PreviewOutcome::Preview(preview)) => preview,
            result => panic!("the disjoint authored edits produce a merge preview: {result:?}"),
        };
        let revision = match branches.merge(main, side, preview.review().unwrap()) {
            Ok(MergeOutcome::Merged {
                revision,
                recomputed,
                ..
            }) => {
                assert!(recomputed.is_complete());
                assert_eq!(recomputed.recomputed().len(), 1);
                revision
            }
            merged => panic!("the graph settles: {merged:?}"),
        };
        drop(preview);
        assert_eq!(revision.get(), before.get() + 1);
        let expected = actions::Observation {
            nodes: initial.nodes,
            links: vec![(a, c)],
            annotation: initial.annotation,
            node_one_values: (0, 0),
        };
        assert_eq!(
            session.run(Inspect { graph: 1 }).unwrap().into_result(),
            expected
        );
        drop(session);
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap_or_else(|denial| panic!("graph Home closes: {denial:?}"))
            .reclaim();

        if let Some(path) = path {
            let reopened = program::open(Some(path), &clock);
            let session = reopened
                .local_session(program::local_owner(), &clock)
                .unwrap();
            assert_eq!(
                session.run(Inspect { graph: 1 }).unwrap().into_result(),
                expected
            );
            drop(session);
            reopened
                .close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .unwrap()
                .reclaim();
        }
    }
}

#[test]
fn fresh_producer_installation_refuses_output_link_reads() {
    let clock = WorthQueryAdmissionClock::system();
    let opened = program::DECLARE_OUTPUT_READ.with(|reads| {
        reads.set(true);
        let opened = program::Home::open_memory(program::config(&clock));
        reads.set(false);
        opened
    });
    let Err(denial) = opened else {
        panic!("a producer cannot read the links it replaces");
    };
    let detail = format!("{denial:?}");
    assert!(
        detail.contains("ProducerBindingMeaningMismatch"),
        "{detail}"
    );
    assert!(detail.contains("fresh-relation.fresh"), "{detail}");
}

type Session<'home> =
    worth_query_host::facade::WorthQueryHostSession<'home, schema::GraphSchema, GraphProgram>;

pub(super) fn settle(home: &program::Home, session: &Session<'_>) {
    let mut demand = session
        .request(&session.fresh_scope())
        .demand(NodeDemand(1))
        .start_in_program::<GraphProgram, NodeGraph>(home.runtime())
        .unwrap()
        .into_continuation();
    let settled = (0..16).any(|_| {
        matches!(
            session.compute().advance_demand(&mut demand).unwrap(),
            Progress::Settled(_)
        )
    });
    assert!(settled, "the initial producer publishes");
    demand.close();
    drop(demand);
}

fn inspect(session: &Session<'_>) -> actions::Observation {
    session.run(Inspect { graph: 1 }).unwrap().into_result()
}

pub(super) fn close(home: program::Home) {
    home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
        .unwrap()
        .reclaim();
}

fn reopen(
    home: program::Home,
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
) -> program::Home {
    if let Some(path) = path {
        close(home);
        program::open(Some(path), clock)
    } else {
        home
    }
}

// Inspect is an action with a commit receipt. Run it on a snapshot branch so
// observation leaves the branch under undo and redo at the exact selected tip.
fn observe(session: &Session<'_>, name: &str) -> actions::Observation {
    let branch = session.branch();
    let branches = session.branches();
    let copy = branches
        .create_branch(
            branch,
            &BranchName::new(name).unwrap(),
            branches.observe(branch).unwrap().revision(),
        )
        .unwrap()
        .branch();
    inspect(&session.clone().on_branch(copy))
}
