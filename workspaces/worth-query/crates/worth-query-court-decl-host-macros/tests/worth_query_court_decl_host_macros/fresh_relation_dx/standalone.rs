use super::*;
use std::path::Path;

#[test]
fn lazy_fresh_publication_replaces_only_owned_links_and_handles_empty_output() {
    for directory in [
        None,
        Some(super::super::test_directory::TestDirectory::new(
            "standalone-fresh-relations",
        )),
    ] {
        let path = directory.as_ref().map(|directory| directory.path());
        for (right, label) in [(1, "replacement"), (2, "empty")] {
            let path = path.map(|base| base.join(label));
            let clock = WorthQueryAdmissionClock::system();
            let home = program::open(path.as_deref(), &clock);
            let session = home.local_session(program::local_owner(), &clock).unwrap();
            settle(&home, &session);
            let initial = inspect(&session);
            let [a, b, c] = initial.nodes;
            let main = session.branch();
            let branches = session.branches();
            let side = branches
                .create_branch(
                    main,
                    &BranchName::new("side").unwrap(),
                    branches.observe(main).unwrap().revision(),
                )
                .unwrap()
                .branch();
            session
                .run(EditGraph {
                    graph: 1,
                    left: true,
                    value: 1,
                    add_link: true,
                })
                .unwrap();
            session
                .clone()
                .on_branch(side)
                .run(EditGraph {
                    graph: 1,
                    left: false,
                    value: right,
                    add_link: false,
                })
                .unwrap();
            let outcome = program::DEFER_OUTPUT.with(|defer| {
                defer.set(true);
                let preview = match branches.preview_merge(main, side).unwrap() {
                    PreviewOutcome::Preview(preview) => preview,
                    other => panic!("a reviewed merge is available: {other:?}"),
                };
                let outcome = branches.merge(main, side, preview.review().unwrap());
                defer.set(false);
                outcome.unwrap()
            });
            match outcome {
                MergeOutcome::Merged { recomputed, .. } => {
                    assert!(recomputed.recomputed().is_empty());
                }
                other => panic!("authored changes merge: {other:?}"),
            }
            let before = observe(&session, "before-replacement");
            assert_eq!(before.nodes, initial.nodes);
            assert_eq!(before.links.len(), 3);
            assert!(before.links.contains(&(a, b)));
            assert!(before.links.contains(&(b, c)));
            let authored = *before
                .links
                .iter()
                .find(|(from, to)| *from == c && !initial.nodes.contains(to))
                .expect("the authored link crosses the producer output boundary");
            drop(session);

            let home = reopen(home, path.as_deref(), &clock);
            let session = home.local_session(program::local_owner(), &clock).unwrap();
            settle(&home, &session);
            let mut links = vec![authored];
            if right == 1 {
                links.push((a, c));
            }
            links.sort_unstable();
            let expected = actions::Observation {
                links,
                ..before.clone()
            };
            assert_eq!(observe(&session, "after-replacement"), expected);
            drop(session);

            let home = reopen(home, path.as_deref(), &clock);
            let session = home.local_session(program::local_owner(), &clock).unwrap();
            assert_eq!(observe(&session, "after-reopen"), expected);
            let undo = session.undo();
            let head = undo.cursor().unwrap().head;
            let undone = undo.undo(head).unwrap();
            assert_eq!(observe(&session, "after-undo"), before);
            undo.redo(undone.current_head).unwrap();
            assert_eq!(observe(&session, "after-redo"), expected);
            drop(session);
            home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
                .unwrap()
                .reclaim();
        }
    }
}

fn reopen(
    home: program::Home,
    path: Option<&Path>,
    clock: &WorthQueryAdmissionClock,
) -> program::Home {
    if let Some(path) = path {
        home.close_with(WorthQueryHomeCloseOptions::DEFAULT)
            .unwrap()
            .reclaim();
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
