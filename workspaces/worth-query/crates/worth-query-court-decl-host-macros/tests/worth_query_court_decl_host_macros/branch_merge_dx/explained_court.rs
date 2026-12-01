//! What a diff and a preview say of why a merge makes of a record what it does.
use worth_query_host::facade::branches::{
    AppliedPolicy, AspectValue, ConflictKind, ConflictValues, MergeDecision, RecordChange,
    SemanticChange, SignedDelta,
};

use super::*;

fn previewed(room: &Stockroom, into: Branch, from: Branch) -> MergePreview {
    match room.preview(into, from) {
        Ok(PreviewOutcome::Preview(preview)) => preview,
        other => panic!("the preview decides: {other:?}"),
    }
}

/// The decision of the one change of `field`.
fn decision<'a>(preview: &'a MergePreview, named: &str) -> &'a MergeDecision {
    let of = |change: &'a SemanticChange| match change {
        SemanticChange::Field {
            column, decision, ..
        } if column.field() == named => decision.as_ref(),
        _ => None,
    };
    let mut found = preview.changes().iter().filter_map(of);
    let decision = found.next().expect("the field's change is decided");
    assert!(found.next().is_none(), "one change of {named}");
    decision
}

fn text(value: Option<&AspectValue>) -> Option<&str> {
    value.and_then(AspectValue::raw_text)
}

#[test]
fn a_counter_says_what_it_adds_up_from() {
    on_each_medium("explained-counter", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "bolt", Edit::Receive(-20));
        room.edit(side, "bolt", Edit::Receive(5));
        room.edit(side, "bolt", Edit::Receive(7));
        let preview = previewed(&room, main, side);
        let decision = decision(&preview, "OnHand");
        assert_eq!(decision.policy(), AppliedPolicy::MonotonicCounter);
        assert_eq!(decision.bases(), [Some(AspectValue::Int64(100))]);
        assert_eq!(decision.base(), Some(&AspectValue::Int64(100)));
        assert_eq!(decision.policy().to_string(), "counter");
        assert_eq!(decision.target(), Some(&AspectValue::Int64(80)));
        assert_eq!(decision.source(), Some(&AspectValue::Int64(112)));
        let counter = decision.counter().expect("a counter's terms");
        let weights = |terms: &[_]| {
            let weight = |term: &worth_query_host::facade::branches::CounterTerm| {
                assert!(!term.shared);
                term.weight
            };
            terms.iter().map(weight).collect::<Vec<_>>()
        };
        assert_eq!(weights(&counter.target), [SignedDelta::from_i64(-20)]);
        assert_eq!(counter.target[0].weight.to_string(), "-20");
        let mut source = weights(&counter.source);
        source.sort_by_key(|weight| weight.magnitude);
        assert_eq!(source, [5, 7].map(SignedDelta::from_i64));
    });
}

#[test]
fn a_one_sided_change_and_a_comparators_choice_say_what_they_chose_between() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", Edit::Retitle("hex bolt".to_owned()));
        room.edit(main, "bolt", Edit::Note("short".to_owned()));
        room.edit(side, "bolt", Edit::Note("a longer note".to_owned()));
        let preview = previewed(&room, main, side);
        let title = decision(&preview, "Title");
        assert_eq!(title.policy(), AppliedPolicy::FailOnConflict);
        assert_eq!(text(title.target()), Some("bolt"));
        assert_eq!(text(title.source()), Some("hex bolt"));
        assert!(title.counter().is_none());
        let notes = decision(&preview, "Notes");
        let AppliedPolicy::Custom(identity) = notes.policy() else {
            panic!("a comparator chose: {notes:?}");
        };
        assert_eq!((identity.name, identity.version), ("longer-notes", 1));
        assert_eq!(text(notes.target()), Some("short"));
        assert_eq!(text(notes.source()), Some("a longer note"));
    });
}

#[test]
fn a_conflict_says_what_it_is_between() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(main, "bolt", Edit::Retitle("long bolt".to_owned()));
        room.edit(side, "bolt", Edit::Retitle("hex bolt".to_owned()));
        room.edit(main, "nut", Edit::Retitle("wing nut".to_owned()));
        room.edit(side, "nut", Edit::Discard);
        let conflicts = room.conflicts(main, side);
        for conflict in &conflicts {
            match (conflict.kind(), conflict.values()) {
                (ConflictKind::BothModified, Some(ConflictValues::Field(decision))) => {
                    assert_eq!(decision.policy(), AppliedPolicy::FailOnConflict);
                    assert_eq!(text(decision.bases()[0].as_ref()), Some("bolt"));
                    assert_eq!(text(decision.target()), Some("long bolt"));
                    assert_eq!(text(decision.source()), Some("hex bolt"));
                }
                (
                    ConflictKind::ModifyDelete,
                    Some(ConflictValues::Record {
                        bases,
                        target,
                        source,
                    }),
                ) => {
                    let held = target.as_ref().expect("the target still holds it");
                    assert_eq!(text(held.field("Title")), Some("wing nut"));
                    let [Some(before)] = bases.as_slice() else {
                        panic!("the base held it: {bases:?}");
                    };
                    assert_eq!(text(before.field("Title")), Some("nut"));
                    assert!(source.is_none());
                    assert_eq!(conflict.kind().code(), "modify_delete");
                }
                other => panic!("an unexpected conflict: {other:?}"),
            }
        }
        assert_eq!(conflicts.len(), 2);
    });
}

#[test]
fn a_created_record_says_every_value_it_is_created_with() {
    on_each_medium("explained-record", |room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        let stocked = Edit::Stock {
            title: "washer".to_owned(),
            on_hand: 40,
        };
        room.edit(side, "washer", stocked);
        let session = room.session();
        let branches = session.branches();
        let preview = previewed(&room, main, side);
        let diff = branches
            .diff(&RefSpec::Head(main), &RefSpec::Head(side))
            .expect("a diff");
        for changes in [preview.changes(), diff.changes()] {
            let created = changes.iter().find_map(|change| match change {
                SemanticChange::Entity {
                    change: RecordChange::Added,
                    values,
                    ..
                } => Some(values),
                _ => None,
            });
            let created = created.expect("the record is created");
            assert_eq!(text(created.field("Title")), Some("washer"));
            assert_eq!(created.field("OnHand"), Some(&AspectValue::Int64(40)));
            assert_eq!(created.field("Nothing"), None);
        }
    });
}

#[test]
fn a_member_of_a_set_says_which_sides_hold_it() {
    in_memory(|room| {
        let (main, side) = (room.main(), room.cut(room.main(), "side"));
        room.edit(side, "bolt", Edit::Label("cold".to_owned()));
        room.edit(side, "bolt", Edit::Unlabel("heavy".to_owned()));
        let preview = previewed(&room, main, side);
        let members: Vec<_> = preview
            .changes()
            .iter()
            .filter_map(|change| match change {
                SemanticChange::Relation {
                    change, decision, ..
                } => Some((*change, decision.expect("a merge decided it"))),
                _ => None,
            })
            .collect();
        assert_eq!(members.len(), 2, "{members:?}");
        for (change, decision) in members {
            assert!(matches!(decision.policy, AppliedPolicy::TombstonedSet(_)));
            let held = (decision.base, decision.target, decision.source);
            match change {
                RecordChange::Added => assert_eq!(held, (false, false, true)),
                RecordChange::Removed => assert_eq!(held, (true, true, false)),
                RecordChange::Moved => panic!("a member does not move"),
            }
        }
    });
}
