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
            .batch()
            .ordered()
            .label("Create Wall")
            .unwrap()
            .run(1, |draft| {
                receive(draft, 1, 2);
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap);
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
        let edited = owned.try_with_session(|session| {
            session
                .batch()
                .ordered()
                .label("Edit Wall")
                .unwrap()
                .run(2, |draft| {
                    receive(draft, 4, 8);
                    Ok::<(), std::convert::Infallible>(())
                })
                .map(Result::unwrap)
        });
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
            .batch()
            .ordered()
            .label("Refused")
            .unwrap()
            .run(1, |draft| {
                receive(draft, 2, -200);
                Ok::<(), std::convert::Infallible>(())
            })
            .map(Result::unwrap);
        assert!(
            matches!(refused, Ok(Outcome::Uncommitted(_))),
            "{refused:?}"
        );
        assert_eq!(desk.cursor(), prior);

        let owned = session.into_owned();
        let refused = owned.try_with_session(|session| {
            session
                .batch()
                .ordered()
                .label("Also refused")
                .unwrap()
                .run(2, |draft| {
                    receive(draft, 2, -200);
                    Ok::<(), std::convert::Infallible>(())
                })
                .map(Result::unwrap)
        });
        assert!(
            matches!(refused, Ok(Outcome::Uncommitted(_))),
            "{refused:?}"
        );
        let empty = owned.try_with_session(|session| {
            session
                .batch()
                .ordered()
                .label("Empty")
                .unwrap()
                .run(3_u64, |_| Ok::<(), std::convert::Infallible>(()))
                .map(Result::unwrap)
        });
        assert!(matches!(empty, Ok(Outcome::Empty)), "{empty:?}");
        assert_eq!(owned.undo().cursor().unwrap(), prior);
        drop(owned);

        let desk = desk.reopened();
        assert_eq!(label(&desk.cursor()), Some("Prior Wall"));
        assert_eq!((desk.on_hand("bolt"), desk.on_hand("nut")), (101, 100));
    });
}

#[derive(Debug, PartialEq, Eq)]
enum MyRefusal {
    BadAnchor,
}

#[test]
fn fallible_ordered_batch_discards_partial_draft_and_retries_on_both_media() {
    on_each_medium("fallible-ordered", |desk| {
        desk.labelled("Prior Wall", "bolt", Edit::Receive(1));
        let prior = desk.cursor();
        let before = desk.home.committed_basis_version();
        let owned = desk.session().into_owned();
        let mut watch = owned.undo().watch().unwrap();
        let stage = stock_edit(
            "stud",
            Edit::Stock {
                title: "Stud".into(),
                on_hand: 3,
            },
        );
        let key = 1_u64;

        let refused = owned
            .try_with_session(|session| {
                session
                    .batch()
                    .ordered()
                    .label("Bad Wall")
                    .unwrap()
                    .run(key, |draft| {
                        draft.push_stage::<ApplicationNoOutputGraph, _>(stage.clone());
                        Err(MyRefusal::BadAnchor)
                    })
            })
            .expect("the Home lends the batch");
        assert!(matches!(refused, Err(MyRefusal::BadAnchor)), "{refused:?}");
        assert_eq!(owned.undo().cursor().unwrap(), prior);
        assert_eq!(watch.try_recv(), None);
        assert_eq!(desk.home.committed_basis_version(), before);
        assert_stud_absent(&desk);
        drop(watch);
        drop(owned);

        let desk = desk.reopened();
        let reopened = desk.cursor();
        assert_eq!(reopened.head.generation(), prior.head.generation());
        assert_eq!(label(&reopened), Some("Prior Wall"));
        assert!(!reopened.can_redo);
        assert_stud_absent(&desk);
        let before = desk.home.committed_basis_version();
        let owned = desk.session().into_owned();
        let mut watch = owned.undo().watch().unwrap();
        let committed = owned
            .try_with_session(|session| {
                session
                    .batch()
                    .ordered()
                    .label("Add Stud Wall")
                    .unwrap()
                    .run(key, |draft| {
                        draft.push_stage::<ApplicationNoOutputGraph, _>(stage);
                        draft.push_stage::<ApplicationNoOutputGraph, _>(stock_edit(
                            "bolt",
                            Edit::Receive(2),
                        ));
                        Ok::<(), MyRefusal>(())
                    })
            })
            .expect("the batch executes")
            .expect("the author accepts");
        let Outcome::Committed(receipt) = committed else {
            panic!("both stages commit: {committed:?}");
        };
        assert_eq!(receipt.stage_count(), 2);
        drop(receipt);
        assert_ne!(desk.home.committed_basis_version(), before);
        let current = desk.cursor();
        assert_eq!(current.head.generation(), prior.head.generation() + 1);
        assert_eq!(label(&current), Some("Add Stud Wall"));
        assert_eq!(
            watch.try_recv(),
            Some(UndoWatchEvent::CursorChanged(current))
        );
        assert_eq!(watch.try_recv(), None);
        drop(watch);
        drop(owned);

        let desk = desk.reopened();
        assert_eq!(label(&desk.cursor()), Some("Add Stud Wall"));
        assert_eq!((desk.on_hand("stud"), desk.on_hand("bolt")), (3, 103));
        assert_eq!(label(&desk.undone().cursor), Some("Prior Wall"));
        assert_stud_absent(&desk);
        assert_eq!(desk.on_hand("bolt"), 101);
        assert_eq!(label(&desk.redone().cursor), Some("Add Stud Wall"));
        assert_eq!((desk.on_hand("stud"), desk.on_hand("bolt")), (3, 103));
    });
}

fn assert_stud_absent(desk: &Desk) {
    let read = desk.session().query(ReadItem { sku: "stud".into() });
    match read {
        Ok(rows) => assert!(rows.is_empty(), "the stud must be absent"),
        Err(denial) => assert!(
            format!("{denial:?}").contains("UnknownEntity"),
            "the stud is absent: {denial:?}"
        ),
    }
}
