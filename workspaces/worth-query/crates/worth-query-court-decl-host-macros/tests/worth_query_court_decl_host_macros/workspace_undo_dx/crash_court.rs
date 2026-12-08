//! Row 9: a Directory Home that dies inside a step reopens consistent. A
//! redo tip pinned before the head moved, or not released after the head
//! reached it, is released on the first cursor read; a historical reader
//! keeps reading the commits a diverging edit abandons until it lets go.
use worth_query_host::facade::undo::WorkspaceStepCutForTest as Cut;

use super::*;

type Snapshot<'session, 'home> =
    worth_query_host::facade::WorthQuerySessionSnapshot<'session, 'home, StockSchema, StockProgram>;

/// Three labelled edits on a Directory desk: `bolt` holds 101, 103, 107.
fn three_edits() -> Desk {
    let label = format!("crash-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let desk = Desk::open(Some(home_path(&label)));
    desk.labelled("Receive one", "bolt", Edit::Receive(1));
    desk.labelled("Receive two", "bolt", Edit::Receive(2));
    desk.labelled("Receive four", "bolt", Edit::Receive(4));
    desk
}

static NEXT: AtomicU64 = AtomicU64::new(0);

#[test]
fn a_crash_after_the_tip_is_pinned_leaves_the_head_and_releases_the_pin() {
    let desk = three_edits();
    let unpinned = desk.pins();
    let tip = desk.cursor();
    desk.session()
        .undo()
        .step_to_cut_for_test(tip.head, Cut::AfterRedoTipPinned)
        .expect("the undo stops after pinning its tip");
    assert_eq!(desk.pins(), unpinned + 1, "the tip is pinned");

    let desk = desk.crashed();
    assert_eq!(
        desk.pins(),
        unpinned,
        "reopen releases the redundant pin before any cursor read"
    );
    let reopened = desk.cursor();
    assert_eq!(
        reopened.head.generation(),
        tip.head.generation(),
        "the head never moved"
    );
    assert_eq!(desk.on_hand("bolt"), 107);
    assert!(!reopened.can_redo, "{reopened:?}");
    assert_eq!(desk.pins(), unpinned, "the redundant pin is released");

    desk.undone();
    assert_eq!(desk.on_hand("bolt"), 103);
    assert_eq!(desk.pins(), unpinned + 1, "a fresh undo pins once");
    desk.redone();
    assert_eq!(desk.pins(), unpinned);
}

#[test]
fn a_crash_after_reaching_the_tip_releases_its_pin_on_reopen() {
    let desk = three_edits();
    let unpinned = desk.pins();
    desk.undone();
    let at_two = desk.cursor();
    desk.session()
        .undo()
        .step_to_cut_for_test(at_two.head, Cut::BeforeRedoTipRelease)
        .expect("the redo stops before releasing the tip");
    assert_eq!(desk.on_hand("bolt"), 107, "the head is the tip");
    assert_eq!(desk.pins(), unpinned + 1, "the tip is still pinned");

    let desk = desk.crashed();
    assert_eq!(desk.on_hand("bolt"), 107);
    let reopened = desk.cursor();
    assert_eq!(reopened.head.generation(), at_two.head.generation() + 1);
    assert!(!reopened.can_redo, "{reopened:?}");
    assert_eq!(desk.pins(), unpinned, "the pin is released at the tip");
    assert!(matches!(desk.redo(reopened.head), Err(UndoDenial::AtTip)));
    use worth_query_host::facade::branches::BranchAuditOperation;
    let assert_audits = |desk: &Desk| {
        let session = desk.session();
        let audit = session.branches().audit_log(None, 64).unwrap();
        let original_principal = audit
            .iter()
            .find(|entry| {
                entry.operation() == Some(BranchAuditOperation::Undo)
                    && entry.revision() == Some(at_two.head.generation())
            })
            .unwrap()
            .principal();
        assert_eq!(original_principal.1, "owner");
        for (operation, revision) in [
            (BranchAuditOperation::Undo, at_two.head.generation()),
            (BranchAuditOperation::Redo, reopened.head.generation()),
        ] {
            let rows: Vec<_> = audit
                .iter()
                .filter(|entry| {
                    entry.operation() == Some(operation) && entry.revision() == Some(revision)
                })
                .collect();
            assert_eq!(rows.len(), 1, "each committed revision is audited once");
            assert_eq!(rows[0].principal(), original_principal);
            assert!(rows[0].refusal_code().is_none());
        }
    };
    assert_audits(&desk);
    assert_audits(&desk.reopened());
}

#[test]
fn a_crash_mid_redo_stack_keeps_every_step_to_the_tip() {
    let desk = three_edits();
    desk.undone();
    desk.undone();
    desk.compact();
    let desk = desk.crashed();
    assert_eq!(desk.on_hand("bolt"), 101);
    assert_eq!(
        desk.cursor().next_redo_label.as_deref(),
        Some("Receive two")
    );
    desk.redone();
    desk.redone();
    assert_eq!(desk.on_hand("bolt"), 107);
}

#[test]
fn a_reader_holding_an_abandoned_tip_keeps_reading_it_until_released() {
    let desk = three_edits();
    let unpinned = desk.pins();
    let session = desk.session();
    let held = session.pin_snapshot().expect("a reader holds the tip");
    let read = |snapshot: &Snapshot<'_, '_>| {
        let rows = snapshot
            .query(ReadItem {
                sku: "bolt".to_owned(),
            })
            .expect("the held commit reads");
        rows.into_iter().next().expect("the item is there").on_hand
    };
    desk.undone();
    desk.labelled("Adjust", "bolt", Edit::Receive(-3));
    assert_eq!(desk.on_hand("bolt"), 100);
    assert_eq!(
        desk.pins(),
        unpinned,
        "the diverging edit released the tip's pin"
    );
    assert_eq!(read(&held), 107, "the reader still holds the tip");
    desk.compact();
    assert_eq!(read(&held), 107, "reclamation spares what a reader holds");
    drop(held);
    drop(session);
    desk.compact();
    let desk = desk.crashed();
    assert_eq!(desk.on_hand("bolt"), 100);
    assert_eq!(desk.pins(), unpinned);
    assert_eq!(label(&desk.cursor()), Some("Adjust"));
}

#[test]
fn a_volatile_home_reconciles_interrupted_steps_without_losing_the_head() {
    let desk = Desk::open(None);
    desk.labelled("Receive one", "bolt", Edit::Receive(1));
    desk.labelled("Receive two", "bolt", Edit::Receive(2));
    let unpinned = desk.pins();
    let session = desk.session();
    let steps = session.undo();
    let original = steps.cursor().unwrap().head;
    steps
        .step_to_cut_for_test(original, Cut::AfterRedoTipPinned)
        .unwrap();
    assert_eq!(desk.pins(), unpinned + 1);
    assert_eq!(steps.cursor().unwrap().head, original);
    assert_eq!(desk.pins(), unpinned);
    let moved = steps.undo(original).unwrap();
    steps
        .step_to_cut_for_test(moved.current_head, Cut::BeforeRedoTipRelease)
        .unwrap();
    assert_eq!(desk.pins(), unpinned + 1);
    assert!(!steps.cursor().unwrap().can_redo);
    assert_eq!(desk.pins(), unpinned);
    assert_eq!(desk.on_hand("bolt"), 103);
}

#[test]
fn a_cursor_inspecting_a_pinned_undo_leaves_the_redo_available() {
    on_each_medium("cursor-during-undo", |desk| {
        desk.labelled("First", "bolt", Edit::Receive(1));
        desk.labelled("Second", "bolt", Edit::Receive(2));
        let studio = desk.session();
        let mcp = desk.session().into_owned();
        let head = studio.undo().cursor().unwrap().head;
        let pins = desk.pins();
        studio
            .undo()
            .inspect_pinned_tip_for_test(head, || {
                std::thread::scope(|scope| {
                    scope
                        .spawn(|| {
                            assert_eq!(desk.pins(), pins + 1);
                            let inspection = mcp.undo().cursor().unwrap();
                            assert_eq!(inspection.head, head);
                            assert!(!inspection.can_redo);
                            assert_eq!(
                                desk.pins(),
                                pins + 1,
                                "the in-flight move still owns its redo pin"
                            );
                        })
                        .join()
                        .unwrap();
                });
            })
            .unwrap();
        assert_eq!(desk.on_hand("bolt"), 101);
        assert!(desk.cursor().can_redo);
        desk.redone();
        assert_eq!(desk.on_hand("bolt"), 103);
    });
}

#[test]
fn an_unresolved_navigation_gets_one_committed_audit_on_reopen() {
    use worth_query_host::facade::branches::BranchAuditOperation;

    let desk = three_edits();
    let before = desk.cursor().head;
    desk.home
        .runtime()
        .runtime()
        .world_operation_control_for_test()
        .stop_after_navigation_record_once_for_test();
    assert!(matches!(
        desk.undo(before),
        Err(UndoDenial::RecoveryRequired)
    ));

    let mut desk = desk.crashed();
    for _ in 0..2 {
        assert_eq!(desk.on_hand("bolt"), 103);
        assert_eq!(desk.cursor().head.generation(), before.generation() + 1);
        let audit = desk.session().branches().audit_log(None, 64).unwrap();
        let undo: Vec<_> = audit
            .iter()
            .filter(|entry| entry.operation() == Some(BranchAuditOperation::Undo))
            .collect();
        assert_eq!(undo.len(), 1, "complete audit trail: {audit:?}");
        assert_eq!(undo[0].revision(), Some(before.generation() + 1));
        assert_eq!(undo[0].principal().1, "owner");
        assert!(undo[0].refusal_code().is_none());
        desk = desk.reopened();
    }
}

#[test]
fn a_journaled_named_gesture_recovers_its_group_and_releases_redo_before_serving() {
    use worth_query_execution::facade::{
        application_home_integration::WorthQueryWorkspaceStepDenial,
        product::WorthQueryExpectedProductBranchAdoptionDenial,
    };
    use worth_query_host::facade::{WorkspaceGestureAdoptDenial, WorthQueryPreviewAdoptDenial};
    use worth_runtime_world::facade::ProductBranchNavigationDenial;

    let desk = Desk::open(Some(home_path("named-group-journal")));
    let serving = desk.cursor().head;
    let (base, target, without_redo) = {
        let session = desk.session();
        let side = super::named_gesture_court::create_side(&session);
        let named = session.on_branch(side.branch());
        named.run(stock_edit("bolt", Edit::Receive(1))).unwrap();
        let without_redo = desk.pins();
        let undo = named.undo();
        let base = undo.undo(undo.cursor().unwrap().head).unwrap().current_head;
        assert_eq!(desk.pins(), without_redo + 1);
        let group = named.into_owned().begin_gesture("Recovered group").unwrap();
        group.run(stock_edit("bolt", Edit::Receive(10))).unwrap();
        let edit = group.run(stock_edit("bolt", Edit::Receive(20))).unwrap();
        let target = edit
            .receipt()
            .committed_product_publication()
            .composite_commit()
            .ordinal();
        drop(edit);
        desk.home
            .runtime()
            .runtime()
            .world_operation_control_for_test()
            .stop_after_navigation_record_once_for_test();
        let (unfinished, denial) = group.adopt().unwrap_err();
        assert!(
            matches!(
                &denial,
                WorkspaceGestureAdoptDenial::Adoption(WorthQueryPreviewAdoptDenial::Adoption(
                    WorthQueryExpectedProductBranchAdoptionDenial::WorkspaceStep(cause)
                )) if matches!(cause.as_ref(), WorthQueryWorkspaceStepDenial::Navigation(
                    ProductBranchNavigationDenial::RecoveryRequired
                ))
            ),
            "expected the journaled navigation to stop: {denial:?}"
        );
        let (unfinished, _) = unfinished
            .cancel()
            .expect_err("the recorded move still needs its fork");
        drop(unfinished);
        (base, target, without_redo)
    };

    let desk = desk.crashed();
    assert_eq!(desk.pins(), without_redo);
    let reopened = desk.cursor().head;
    assert_eq!(
        reopened.selected_commit().ordinal(),
        serving.selected_commit().ordinal()
    );
    assert_eq!(reopened.generation(), serving.generation());
    let caller = desk.session();
    assert!(caller.workspace().unsettled_gestures().unwrap().is_empty());
    let side = caller
        .branches()
        .branch(&super::named_gesture_court::side_name())
        .unwrap()
        .unwrap();
    let named = caller.on_branch(side.branch());
    let undo = named.undo();
    let settled = undo.cursor().unwrap();
    assert_eq!(settled.head.selected_commit().ordinal(), target);
    assert_eq!(settled.head.generation(), base.generation() + 1);
    assert_eq!(label(&settled), Some("Recovered group"));
    let undone = undo.undo(settled.head).unwrap();
    assert_eq!(
        undone.current_head.selected_commit().ordinal(),
        base.selected_commit().ordinal()
    );
}
