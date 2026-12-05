//! A gesture refresh publishes the whole application result or no commit.
use super::{
    edit,
    family::{PartShape, Parts},
    invariant::LARGEST,
    Shop, Verb,
};
use crate::test_directory::TestDirectory;
use std::path::Path;

const CHAIN: [(u64, u64); 2] = [(2, 1), (3, 2)];

#[test]
fn memory_refresh_publishes_once() {
    publishes_once(None);
}

#[test]
fn directory_refresh_publishes_once() {
    let directory = TestDirectory::new("feature-refresh-single-publication");
    publishes_once(Some(directory.path()));
}

#[test]
fn memory_late_refusal_publishes_nothing() {
    late_refusal_publishes_nothing(None);
}

#[test]
fn directory_late_refusal_publishes_nothing() {
    let directory = TestDirectory::new("feature-refresh-no-publication");
    late_refusal_publishes_nothing(Some(directory.path()));
}

fn publishes_once(directory: Option<&Path>) {
    let shop = Shop::open_on(directory, 4, &CHAIN, &[]);
    let session = shop.session();
    let gesture = session
        .workspace()
        .begin_gesture("edit and refresh")
        .unwrap();
    let initial = gesture
        .select_workspace_target()
        .pin_snapshot()
        .unwrap()
        .selected_commit()
        .ordinal();
    let result = gesture
        .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(10)))
        .unwrap();
    assert_eq!(result.refreshed(), &[2, 3]);
    let permit = result.into_permit();
    let settled = permit
        .select_workspace_target()
        .pin_snapshot()
        .unwrap()
        .selected_commit()
        .ordinal();
    let published = permit.select_workspace_target();
    assert_eq!(*published.read::<PartShape>(&4, &()).unwrap(), 1);
    assert_eq!(shop.rebuilt(), [2, 3]);
    let _ = permit.cancel();
    assert_eq!(settled - initial, 1);
}

fn late_refusal_publishes_nothing(directory: Option<&Path>) {
    let shop = Shop::open_on(directory, 3, &CHAIN, &[]);
    let session = shop.session();
    let gesture = session.workspace().begin_gesture("late refusal").unwrap();
    let initial = shop.home.committed_basis_version();
    let refusal = gesture
        .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(LARGEST - 1)))
        .err()
        .expect("the last refresh refuses");
    let (denial, retained) = refusal.into_parts();
    assert!(
        matches!(
            denial,
            worth_query_host::facade::workspace::WorthQueryFeatureRefreshDenial::Refresh {
                feature: 3,
                ..
            }
        ),
        "{denial:?}",
    );
    assert!(retained.is_none());
    assert_eq!(shop.shapes(3), [1, 2, 3]);
    assert!(!shop.home.committed_basis_version().changed_since(initial));
}

#[test]
fn memory_reader_sees_the_old_head_during_the_last_refresh() {
    sees_old_head_during_refresh(None);
}

#[test]
fn directory_reader_sees_the_old_head_during_the_last_refresh() {
    let directory = TestDirectory::new("feature-refresh-concurrent-reader");
    sees_old_head_during_refresh(Some(directory.path()));
}

fn sees_old_head_during_refresh(directory: Option<&Path>) {
    use std::{sync::mpsc, time::Duration};

    let shop = Shop::open_on(directory, 3, &CHAIN, &[]);
    let session = shop.session();
    let gesture = session
        .workspace()
        .begin_gesture("refresh with a reader")
        .unwrap();
    let observer = gesture.select_workspace_target().into_owned();
    let initial = observer
        .with_session(|fork| fork.pin_snapshot().unwrap().selected_commit().ordinal())
        .unwrap();
    let (assembling, resume) = mpsc::channel();
    let (finished, observed) = mpsc::channel();
    let promptly = Duration::from_secs(5);
    shop.editor.during_rebuild(3, move || {
        assembling.send(()).unwrap();
        observed
            .recv_timeout(promptly)
            .expect("the reader can pin the branch during assembly");
    });
    let result = std::thread::scope(|threads| {
        let reader = threads.spawn(move || {
            resume
                .recv_timeout(promptly)
                .expect("the last stage starts");
            observer
                .with_session(|fork| {
                    let pin = fork.pin_snapshot().unwrap();
                    assert_eq!(pin.selected_commit().ordinal(), initial);
                    assert_eq!(*fork.read::<PartShape>(&1, &()).unwrap(), 1);
                    assert_eq!(*fork.read::<PartShape>(&2, &()).unwrap(), 2);
                    assert_eq!(*fork.read::<PartShape>(&3, &()).unwrap(), 3);
                })
                .unwrap();
            finished.send(()).unwrap();
        });
        let result = gesture.run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(10)));
        reader.join().unwrap();
        result.unwrap()
    });
    let permit = result.into_permit();
    let fork = permit.select_workspace_target();
    assert_eq!(
        fork.pin_snapshot().unwrap().selected_commit().ordinal(),
        initial + 1
    );
    assert_eq!(*fork.read::<PartShape>(&1, &()).unwrap(), 10);
    assert_eq!(*fork.read::<PartShape>(&2, &()).unwrap(), 11);
    assert_eq!(*fork.read::<PartShape>(&3, &()).unwrap(), 12);
    permit.cancel().unwrap();
}

#[test]
fn a_discovered_refresh_preserves_handler_denials_and_interruptions() {
    use worth_query_host::facade::{
        primary_graph::{HandlerFailure, WorthQueryOperationBodyDenial},
        workspace::WorthQueryFeatureRefreshDenial,
        WorthQuerySessionRunDenial,
    };

    for (failure, expected) in [
        (
            HandlerFailure::domain_refusal(
                "part_stock_missing",
                "No replacement stock is available.",
            ),
            "part_stock_missing",
        ),
        (HandlerFailure::cancelled(), "cancelled"),
        (HandlerFailure::deadline_exceeded(), "deadline"),
    ] {
        let shop = Shop::open(3, &CHAIN, &[]);
        let session = shop.session();
        let gesture = session
            .workspace()
            .begin_gesture("refused rebuild")
            .unwrap();
        let initial = shop.home.committed_basis_version();
        shop.editor.refuse_rebuild(3, failure);
        let (denial, retained) = gesture
            .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(10)))
            .err()
            .expect("the last refresh refuses")
            .into_parts();
        let WorthQueryFeatureRefreshDenial::Refresh { feature: 3, cause } = denial else {
            panic!("part 3 must own the refusal: {denial:?}");
        };
        match cause {
            WorthQuerySessionRunDenial::DomainDenied(domain_denial) => {
                let WorthQueryOperationBodyDenial::DomainRefused(cause) = *domain_denial else {
                    panic!("expected the declared domain refusal");
                };
                assert_eq!(cause.code(), expected);
                assert_eq!(cause.message(), "No replacement stock is available.");
            }
            WorthQuerySessionRunDenial::Cancelled => assert_eq!(expected, "cancelled"),
            WorthQuerySessionRunDenial::DeadlineExceeded => assert_eq!(expected, "deadline"),
            other => panic!("part 3 must retain its handler refusal: {other:?}"),
        }
        assert!(retained.is_none());
        assert_eq!(shop.rebuilt(), [2]);
        assert_eq!(shop.shapes(3), [1, 2, 3]);
        assert!(!shop.home.committed_basis_version().changed_since(initial));
    }
}
