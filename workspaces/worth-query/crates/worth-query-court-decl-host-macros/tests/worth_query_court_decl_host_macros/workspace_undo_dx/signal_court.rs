//! A navigated Directory Home can author new Signal truth from its selected point.
use super::*;
use worth_query_host::facade::product::WorthQueryProductBranch;

fn signal_edit_on(desk: &Desk, branch: WorthQueryProductBranch) -> u64 {
    let session = desk.session();
    let request = session.fresh_scope();
    let graph = desk.home.runtime().runtime();
    let publication = graph.prepare_signal_only_publication_for_test(branch, &request)();
    publication
        .commit()
        .basis()
        .signal_basis()
        .observation()
        .generation()
        .get()
}

fn fork_both_owners_on(
    desk: &Desk,
    source: WorthQueryProductBranch,
    name: &str,
) -> WorthQueryProductBranch {
    use worth_query_execution::facade::product::{
        WorthQueryProductBranchCreateError as CreateError,
        WorthQueryProductBranchCreationContinuation as Continued,
    };
    let session = desk.session();
    let request = session.fresh_scope();
    let graph = desk.home.runtime().runtime();
    graph
        .with_application_advancement(&request, |phase| {
            let mut recovery = match graph
                .branches()
                .fork(source)
                .with_reusable_name(name.to_owned())
                .components(|owners| owners.fork_relational().fork_signal())
                .create(&phase)
            {
                Ok(branch) => return branch,
                Err(CreateError::ProductUnpublished(recovery)) => recovery,
                Err(other) => panic!("forks both Relational and Signal owners: {other:?}"),
            };
            loop {
                match recovery.continue_in_advancement(&phase) {
                    Ok(Continued::Performed(branch)) => return branch,
                    Err(failure) => {
                        recovery = failure.into_recovery();
                        std::thread::yield_now();
                    }
                    Ok(other) => panic!("drives durable fork creation: {other:?}"),
                }
            }
        })
        .expect("advancement")
}

fn non_active_branch(desk: &Desk) -> WorthQueryProductBranch {
    let active = desk.home.active_branch();
    let graph = desk.home.runtime().runtime();
    let observation =
        worth_query_execution::facade::application_home_integration::home_world_ports(graph)
            .observation_port();
    let installed = with_execution(|execution| observation.installed_product_branches(execution))
        .expect("installed branches");
    installed
        .branches()
        .iter()
        .map(|entry| {
            worth_query_execution::facade::application_home_integration::home_product_branch(
                entry.lifecycle_incarnation(),
            )
        })
        .find(|branch| *branch != active)
        .expect("forked branch survives reopen")
}

#[test]
fn a_directory_signal_edit_commits_after_undo_live_and_after_cold_reopen() {
    for reopen in [false, true] {
        let desk = Desk::open(Some(home_path(if reopen {
            "signal-edit-reopened"
        } else {
            "signal-edit-live"
        })));
        desk.labelled("Base", "bolt", Edit::Receive(1));
        let original = desk.cursor().head;
        let tip_signal_generation = signal_edit_on(&desk, desk.home.active_branch());
        let undone = desk.undone();
        assert_eq!(undone.current_head.generation(), original.generation() + 2);
        let desk = if reopen { desk.reopened() } else { desk };
        assert!(desk.cursor().can_redo);
        assert!(signal_edit_on(&desk, desk.home.active_branch()) > tip_signal_generation);
        assert_eq!(desk.cursor().head.generation(), original.generation() + 3);
        assert!(!desk.cursor().can_redo);
        let desk = desk.reopened();
        assert_eq!(desk.cursor().head.generation(), original.generation() + 3);
    }
}

#[test]
fn forking_from_a_rewound_directory_signal_head_reopens_and_advances_both_branches() {
    let desk = Desk::open(Some(home_path("signal-fork-from-rewound")));
    desk.labelled("Base", "bolt", Edit::Receive(1));
    let main = desk.home.active_branch();
    assert_eq!(signal_edit_on(&desk, main), 1);
    assert_eq!(signal_edit_on(&desk, main), 2);
    desk.undone();

    let _side = fork_both_owners_on(&desk, main, "from-rewound");

    let desk = desk.reopened();
    let main = desk.home.active_branch();
    let side = non_active_branch(&desk);
    assert!(signal_edit_on(&desk, main) > 2);
    assert_eq!(signal_edit_on(&desk, side), 1);
    let _desk = desk.reopened();
}

#[test]
fn advancing_signal_on_source_does_not_block_undo_on_independent_directory_fork() {
    on_each_medium("signal-fork-independent-undo", |desk| {
        desk.labelled("Base", "bolt", Edit::Receive(1));
        let main = desk.home.active_branch();
        assert_eq!(signal_edit_on(&desk, main), 1);

        let side = fork_both_owners_on(&desk, main, "independent");
        assert_eq!(signal_edit_on(&desk, main), 2);

        {
            let forked = desk.session().on_branch(side);
            let head = forked.undo().cursor().unwrap().head;
            forked.undo().undo(head).expect("fork undoes back to A");
        }
        let desk = desk.reopened();
        let main = desk.home.active_branch();
        let side = non_active_branch(&desk);
        {
            let forked = desk.session().on_branch(side);
            let head = forked.undo().cursor().unwrap().head;
            forked.undo().redo(head).expect("fork redoes back to B");
            let head = forked.undo().cursor().unwrap().head;
            forked.undo().undo(head).expect("fork undoes again to A");
        }
        assert!(signal_edit_on(&desk, side) > 0);
        assert!(signal_edit_on(&desk, main) > 2);
        let _desk = desk.reopened();
    });
}
