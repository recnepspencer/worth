//! Modal groups settle on the personal named reference that owns their base.
use worth_query_host::facade::{
    branches::{BranchDenial, BranchEntry, BranchName, BranchProtection},
    diagnostics::TransactionTapConfig,
    workspace::SessionWorkspaceDenial,
    WorkspaceGestureAdoptDenial, WorkspaceGestureAdoption, WorthQueryPreviewAdoptDenial,
};

use super::*;

pub(super) fn create_side(session: &Session<'_>) -> BranchEntry {
    let main = session.branches().observe(session.branch()).unwrap();
    session
        .branches()
        .create_branch(main.branch(), &side_name(), main.revision())
        .unwrap()
}

pub(super) fn side_name() -> BranchName {
    BranchName::new("side").unwrap()
}

#[track_caller]
fn on_hand(session: &Session<'_>) -> i64 {
    session
        .query(ReadItem {
            sku: "bolt".to_owned(),
        })
        .unwrap()[0]
        .on_hand
}

#[test]
fn a_named_group_preserves_its_reference_releases_redo_and_emits_one_transition() {
    on_each_medium("named-group", |desk| {
        let serving = desk.session();
        let side = create_side(&serving);
        let named = serving.clone().on_branch(side.branch());
        let serving_head = desk.cursor().head;
        named.run(stock_edit("bolt", Edit::Receive(1))).unwrap();
        named.run(stock_edit("bolt", Edit::Receive(2))).unwrap();
        let undo = named.undo();
        let without_redo = desk.pins();
        let before = undo.undo(undo.cursor().unwrap().head).unwrap().cursor;
        assert!(before.can_redo);
        assert_eq!(desk.pins(), without_redo + 1);

        let owned = named.clone().into_owned();
        let group = owned.undo().begin_group("Receive stock").unwrap();
        group.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        let last = group.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
        let fork = last.receipt().product_branch();
        let commit = *last
            .receipt()
            .committed_product_publication()
            .composite_commit();
        drop(last);
        assert_eq!(on_hand(&named), 101);
        let tap = desk
            .home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(8).unwrap(), || {})
            .unwrap();
        let adopted = group.adopt_and_pin().map_err(|(_, denial)| denial).unwrap();
        let WorkspaceGestureAdoption::AdoptedWithPin { receipt, snapshot } = adopted else {
            panic!("the changed named group must return its read pin");
        };
        assert_eq!(
            desk.pins(),
            without_redo,
            "settlement releases the old redo pin"
        );
        assert_eq!(receipt.branch, side.branch());
        assert_eq!(receipt.commit, commit);
        assert_eq!(
            snapshot
                .query(ReadItem {
                    sku: "bolt".to_owned()
                })
                .unwrap()[0]
                .on_hand,
            131
        );
        drop(snapshot);
        assert_eq!(desk.home.active_branch(), serving.branch());
        assert_eq!(desk.cursor().head, serving_head);
        let found = serving.branches().branch(&side_name()).unwrap().unwrap();
        assert_eq!(found.branch(), side.branch());
        assert!(serving.branches().observe(fork).is_err());
        assert!(serving.workspace().unsettled_gestures().unwrap().is_empty());
        let head = undo.cursor().unwrap();
        assert_eq!(head.head.generation(), before.head.generation() + 1);
        assert_eq!(*head.head.selected_commit(), commit);
        assert_eq!(label(&head), Some("Receive stock"));
        assert!(!head.can_redo);
        let events = tap.drain_since(0).events;
        assert_eq!(events.len(), 1, "one settled head transition");
        assert_eq!(events[0].operation_id, "adopt_gesture");
        assert_eq!(events[0].branch_name, "side");
        assert_eq!(events[0].resulting_head, Some(head.head));
        let undone = undo.undo(head.head).unwrap();
        assert_eq!(
            undone.current_head.selected_commit(),
            before.head.selected_commit()
        );
        assert_eq!(on_hand(&named), 101);
        let redone = undo.redo(undone.current_head).unwrap();
        assert_eq!(*redone.current_head.selected_commit(), commit);
        assert_eq!(on_hand(&named), 131);
    });
}

#[test]
fn an_unchanged_named_gesture_preserves_the_head_and_redo_pin() {
    on_each_medium("unchanged-named-gesture", |desk| {
        let named = desk
            .session()
            .on_branch(create_side(&desk.session()).branch());
        named.run(stock_edit("bolt", Edit::Receive(1))).unwrap();
        let undo = named.undo();
        let before = undo.undo(undo.cursor().unwrap().head).unwrap().cursor;
        let pins = desk.pins();
        let tap = desk
            .home
            .diagnostics()
            .subscribe_transactions(TransactionTapConfig::bounded(4).unwrap(), || {})
            .unwrap();
        let gesture = named.clone().into_owned().begin_gesture("Inspect").unwrap();
        let fork = gesture.with_session(|preview| preview.branch());
        let settled = gesture
            .adopt_and_pin()
            .map_err(|(_, denial)| denial)
            .unwrap();
        let WorkspaceGestureAdoption::Unchanged {
            receipt,
            snapshot,
            pending_cleanup,
        } = settled
        else {
            panic!("an untouched named fork must settle without moving its parent");
        };
        assert_eq!(receipt.branch, named.branch());
        assert_eq!(&receipt.commit, before.head.selected_commit());
        assert!(snapshot.is_some());
        assert!(pending_cleanup.is_none());
        drop(snapshot);
        assert_eq!(desk.pins(), pins);
        assert_eq!(undo.cursor().unwrap(), before);
        assert!(named.branches().observe(fork).is_err());
        assert!(tap.drain_since(0).events.is_empty());
        undo.redo(before.head).unwrap();
        assert_eq!(on_hand(&named), 101);
    });
}

#[test]
fn a_concurrent_commit_on_the_named_parent_refuses_adoption() {
    on_each_medium("named-gesture-cas", |desk| {
        let named = desk
            .session()
            .on_branch(create_side(&desk.session()).branch());
        let gesture = named
            .clone()
            .into_owned()
            .begin_gesture("Receive stock")
            .unwrap();
        gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        named.run(stock_edit("bolt", Edit::Receive(1))).unwrap();
        let concurrent = named.undo().cursor().unwrap().head;
        let (gesture, denial) = gesture.adopt().unwrap_err();
        let WorkspaceGestureAdoptDenial::ParentBranchAdvanced {
            actual: Some(actual),
        } = denial
        else {
            panic!("expected the exact conflicting named head, got {denial:?}");
        };
        assert_eq!(actual.branch, named.branch());
        assert_eq!(&actual.commit, concurrent.selected_commit());
        assert_eq!(actual.head_token(), concurrent);
        assert_eq!(named.undo().cursor().unwrap().head, concurrent);
        assert_eq!(on_hand(&named), 101);
        assert_eq!(desk.on_hand("bolt"), 100);
        gesture.cancel().map_err(|(_, denial)| denial).unwrap();
        assert!(named.workspace().unsettled_gestures().unwrap().is_empty());
    });
}

#[test]
fn reopen_keeps_the_named_group_and_retires_an_unfinished_fork() {
    let desk = Desk::open(Some(home_path("named-gesture-orphan")));
    let main = desk.cursor().head;
    let (side_ordinal, group_commit, base_commit, orphan) = {
        let side = create_side(&desk.session());
        let named = desk.session().on_branch(side.branch());
        let base = named.undo().cursor().unwrap().head;
        let group = named
            .clone()
            .into_owned()
            .begin_gesture("Receive stock")
            .unwrap();
        group.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        group.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
        let receipt = group.adopt().map_err(|(_, denial)| denial).unwrap();
        let unfinished = named
            .clone()
            .into_owned()
            .begin_gesture("Unfinished")
            .unwrap();
        let edit = unfinished
            .run(stock_edit("bolt", Edit::Receive(100)))
            .unwrap();
        let orphan = edit.receipt().product_branch().occurrence_ordinal();
        drop((edit, unfinished));
        assert_eq!(named.workspace().unsettled_gestures().unwrap().len(), 1);
        (
            side.branch().occurrence_ordinal(),
            receipt.commit.ordinal(),
            base.selected_commit().ordinal(),
            orphan,
        )
    };
    with_execution(|request| desk.home.checkpoint(request)).unwrap();
    let desk = desk.crashed();
    let serving = desk.session();
    let side = serving.branches().branch(&side_name()).unwrap().unwrap();
    assert_eq!(side.branch().occurrence_ordinal(), side_ordinal);
    assert_eq!(
        desk.cursor().head.selected_commit().ordinal(),
        main.selected_commit().ordinal()
    );
    assert_eq!(desk.cursor().head.generation(), main.generation());
    let inventory = desk
        .home
        .branches()
        .installed_product_branches(&serving)
        .unwrap();
    assert!(inventory
        .branches()
        .iter()
        .all(|entry| entry.lifecycle_incarnation().ordinal() != orphan));
    assert!(serving.workspace().unsettled_gestures().unwrap().is_empty());

    let named = serving.on_branch(side.branch());
    let undo = named.undo();
    let landed = undo.cursor().unwrap();
    assert_eq!(landed.head.selected_commit().ordinal(), group_commit);
    assert_eq!(label(&landed), Some("Receive stock"));
    assert_eq!(on_hand(&named), 130);
    let undone = undo.undo(landed.head).unwrap();
    assert_eq!(undone.current_head.selected_commit().ordinal(), base_commit);
    assert_eq!(on_hand(&named), 100);
    let redone = undo.redo(undone.current_head).unwrap();
    assert_eq!(
        redone.current_head.selected_commit().ordinal(),
        group_commit
    );
    assert_eq!(on_hand(&named), 130);
}

#[test]
fn a_borrowed_named_group_settles_through_the_home_operator() {
    let desk = Desk::open(None);
    let session = desk.session();
    let named = session.clone().on_branch(create_side(&session).branch());
    let base = named.undo().cursor().unwrap().head;
    let group = named.undo().begin_group("Receive stock").unwrap();
    let preview = group.select_workspace_target();
    preview.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
    preview.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
    let fork = preview.branch();
    drop(preview);
    assert_eq!(
        desk.home
            .branches()
            .adopt_preview(group.complete())
            .unwrap(),
        fork
    );
    assert!(session.branches().observe(fork).is_err());
    let undo = named.undo();
    let landed = undo.cursor().unwrap();
    assert_eq!(on_hand(&named), 130);
    assert_eq!(
        undo.undo(landed.head)
            .unwrap()
            .current_head
            .selected_commit(),
        base.selected_commit()
    );
    assert_eq!(on_hand(&named), 100);
    assert_eq!(desk.home.active_branch(), session.branch());
}

#[test]
fn named_gestures_refuse_protection_and_environment_forks() {
    use worth_query_host::facade::{
        admission::authenticated_principal::{
            WorthQueryCancellationSource, WorthQueryRequestScope,
        },
        forks::ForkSpec,
    };

    let desk = Desk::open(None);
    let serving = desk.session();
    let side = create_side(&serving);
    let named = serving.clone().on_branch(side.branch());
    let owned = named.clone().into_owned();
    let gesture = owned.begin_gesture("Receive stock").unwrap();
    gesture.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
    serving
        .branches()
        .set_protection(
            side.branch(),
            BranchProtection::protected().forbid_direct_writes(),
        )
        .unwrap();
    assert!(matches!(
        named.workspace().begin_gesture("Protected"),
        Err(SessionWorkspaceDenial::SharedBranch)
    ));
    assert!(matches!(
        owned.begin_gesture("Protected"),
        Err(SessionWorkspaceDenial::SharedBranch)
    ));
    let (gesture, denial) = gesture.adopt().unwrap_err();
    assert!(matches!(
        denial,
        WorkspaceGestureAdoptDenial::Adoption(WorthQueryPreviewAdoptDenial::Authorization(
            SessionWorkspaceDenial::SharedBranch
        ))
    ));
    gesture.cancel().map_err(|(_, denial)| denial).unwrap();
    assert_eq!(on_hand(&named), 100);

    let environment = serving
        .branches()
        .fork_environment(ForkSpec::sandbox("gesture-sandbox"))
        .unwrap();
    let scope = WorthQueryRequestScope::new(
        None,
        WorthQueryCancellationSource::new().token(),
        desk.clock.clone(),
    );
    let fork = environment.session(serving.principal(), &scope).unwrap();
    for session in [&*fork, &serving.clone().on_branch(fork.branch())] {
        assert!(matches!(
            session.workspace().begin_gesture("Confined"),
            Err(SessionWorkspaceDenial::Branch(BranchDenial::ForkConfined))
        ));
        assert!(matches!(
            session.clone().into_owned().begin_gesture("Confined"),
            Err(SessionWorkspaceDenial::Branch(BranchDenial::ForkConfined))
        ));
    }
}
