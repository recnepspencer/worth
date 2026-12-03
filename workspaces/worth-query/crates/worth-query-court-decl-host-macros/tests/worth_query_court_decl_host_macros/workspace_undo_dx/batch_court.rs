//! Ordered envelopes produce one named workspace step on each storage medium.
use worth_query_decl::facade::application_program::ApplicationNoOutputGraph;
use worth_query_host::facade::{
    application_entry::{WorthQueryEditEnvelopeOutcome as Outcome, WorthQueryRuntimeEditEnvelope},
    undo::UndoWatchEvent,
};

use super::*;

type Stages<'a, 'program> =
    WorthQueryRuntimeEditEnvelope<'a, 'program, StockSchema, StockProgram, u64>;

fn receive(stages: &mut Stages<'_, '_>, bolt: i64, nut: i64) {
    stages.push_stage::<ApplicationNoOutputGraph, _>(stock_edit("bolt", Edit::Receive(bolt)));
    stages.push_stage::<ApplicationNoOutputGraph, _>(stock_edit("nut", Edit::Receive(nut)));
}

#[test]
fn labeled_ordered_batches_undo_and_redo_on_both_media() {
    on_each_medium("labeled-ordered", |desk| {
        let base = desk.cursor();
        let session = desk.session();
        let created = session
            .with_step_label("Create Wall")
            .unwrap()
            .batch()
            .ordered_runtime_stages(1, |draft| receive(draft, 1, 2));
        let Ok(Outcome::Committed(receipt)) = created else {
            panic!("the borrowed batch commits: {created:?}");
        };
        assert_eq!(receipt.stage_count(), 2);
        drop(receipt);
        let created = desk.cursor();
        assert_eq!(created.head.generation(), base.head.generation() + 1);
        assert_eq!(label(&created), Some("Create Wall"));

        let owned = session.into_owned();
        let mut watch = owned.undo().watch().unwrap();
        let edited = owned
            .with_step_label("Edit Wall")
            .unwrap()
            .batch()
            .ordered_runtime_stages(2, |draft| receive(draft, 4, 8));
        let Ok(Outcome::Committed(receipt)) = edited else {
            panic!("the owned batch commits: {edited:?}");
        };
        assert_eq!(receipt.stage_count(), 2);
        drop(receipt);
        let edited = owned.undo().cursor().unwrap();
        assert_eq!(edited.head.generation(), created.head.generation() + 1);
        assert_eq!(label(&edited), Some("Edit Wall"));
        assert_eq!(
            watch.try_recv(),
            Some(UndoWatchEvent::CursorChanged(edited))
        );
        drop(watch);
        drop(owned);

        let desk = desk.reopened();
        assert_eq!(label(&desk.cursor()), Some("Edit Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (105, 110));
        let created = desk.undone();
        assert_eq!(label(&created.cursor), Some("Create Wall"));
        assert_eq!(created.cursor.next_redo_label.as_deref(), Some("Edit Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (101, 102));
        let base = desk.undone();
        assert_eq!(base.cursor.next_redo_label.as_deref(), Some("Create Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (100, 100));
        assert_eq!(label(&desk.redone().cursor), Some("Create Wall"));
        assert_eq!(label(&desk.redone().cursor), Some("Edit Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (105, 110));
    });
}

#[test]
fn refused_and_empty_labeled_batches_preserve_the_prior_step_on_both_media() {
    on_each_medium("labeled-refused", |desk| {
        desk.labelled("Prior Wall", "bolt", Edit::Receive(1));
        let prior = desk.cursor();
        let session = desk.session();
        let refused = session
            .with_step_label("Refused")
            .unwrap()
            .batch()
            .ordered_runtime_stages(1, |draft| receive(draft, 2, -200));
        assert!(
            matches!(refused, Ok(Outcome::Uncommitted(_))),
            "{refused:?}"
        );
        assert_eq!(desk.cursor(), prior);

        let owned = session.into_owned();
        let refused = owned
            .with_step_label("Also refused")
            .unwrap()
            .batch()
            .ordered_runtime_stages(2, |draft| receive(draft, 2, -200));
        assert!(
            matches!(refused, Ok(Outcome::Uncommitted(_))),
            "{refused:?}"
        );
        let empty = owned
            .with_step_label("Empty")
            .unwrap()
            .batch()
            .ordered_runtime_stages(3_u64, |_| {});
        assert!(matches!(empty, Ok(Outcome::Empty)), "{empty:?}");
        assert_eq!(owned.undo().cursor().unwrap(), prior);
        drop(owned);

        let desk = desk.reopened();
        assert_eq!(label(&desk.cursor()), Some("Prior Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (101, 100));
    });
}
