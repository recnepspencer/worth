//! Reopen an undone Directory batch, redo its tip, then edit from the root.
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::application_entry::WorthQueryEditEnvelopeOutcome;
use worth_relational::facade::inspection::{observe_maintenance_work, SymbolPreparationEvent};

use super::{
    atomic_merge_court::reopen,
    program::FootprintGraph,
    resize::Resize,
    sizing::{Widen, WidenAndMeasure},
    *,
};

fn resize_batch(session: &Session<'_>, key: u64, increase: u64, measure: bool) {
    let outcome = session
        .batch()
        .ordered()
        .run(key, |draft| {
            let width = program::WIDTH + increase;
            if measure {
                draft.push_stage::<FootprintGraph, _>(WidenAndMeasure { part: 1, width });
            } else {
                draft.push_stage::<ApplicationNoOutputGraph, _>(Widen { part: 1, width });
            }
            draft.push_stage::<ApplicationNoOutputGraph, _>(Resize { part: 2, increase });
            Ok::<(), std::convert::Infallible>(())
        })
        .map(Result::unwrap);
    let Ok(WorthQueryEditEnvelopeOutcome::Committed(receipt)) = outcome else {
        panic!("the ordered resize batch commits: {outcome:?}");
    };
    assert_eq!(receipt.stage_count(), 2);
}

fn dimensions(session: &Session<'_>) -> (u64, u64) {
    let part = part(session, 2);
    (part.width, part.depth)
}

#[test]
fn a_narrow_ordered_batch_can_diverge_after_redoing_a_cold_directory_tip() {
    let directory = temp_home("cold-ordered-batch");
    let workshop = Workshop::open(Some(&directory));
    let session = workshop.session();
    let undo = session.undo();
    let root = undo.cursor().unwrap().head.selected_commit().ordinal();
    assert_eq!(dimensions(&session), (2, 3));
    assert_eq!(footprint(&session, 1), None);

    resize_batch(&session, 1, 4, false);
    let tip = undo.cursor().unwrap().head;
    assert_ne!(tip.selected_commit().ordinal(), root);
    assert_eq!(dimensions(&session), (6, 7));
    assert_eq!(part(&session, 1).width, 6);
    let undone = undo.undo(tip).unwrap().current_head;
    assert_eq!(undone.selected_commit().ordinal(), root);
    drop(session);
    let workshop = reopen(workshop, Some(&directory));
    let session = workshop.session();
    let undo = session.undo();
    let reopened = undo.cursor().unwrap();
    assert_eq!(reopened.head.selected_commit().ordinal(), root);
    assert!(reopened.can_redo);
    let redone = undo.redo(reopened.head).unwrap().current_head;
    assert_eq!(
        redone.selected_commit().ordinal(),
        tip.selected_commit().ordinal()
    );
    let rewound = undo.undo(redone).unwrap().current_head;
    assert_eq!(rewound.selected_commit().ordinal(), root);

    let ((), observed) = observe_maintenance_work(1024, || resize_batch(&session, 2, 7, true));
    let late_retry = [
        SymbolPreparationEvent::AssemblerCallback,
        SymbolPreparationEvent::ColdBucketRetry,
        SymbolPreparationEvent::RoundStarted,
        SymbolPreparationEvent::AssemblerCallback,
    ];
    assert!(
        observed
            .symbol_preparation
            .windows(late_retry.len())
            .any(|events| events == late_retry),
        "the cold symbol retry must reenter assembly: {:?}",
        observed.symbol_preparation,
    );
    assert_eq!(dimensions(&session), (9, 10));
    assert_eq!(footprint(&session, 1), Some(27));
    let divergent = undo.cursor().unwrap();
    assert_ne!(
        divergent.head.selected_commit().ordinal(),
        tip.selected_commit().ordinal()
    );
    assert_eq!(divergent.head.generation(), rewound.generation() + 1);
    assert!(!divergent.can_redo);
}
