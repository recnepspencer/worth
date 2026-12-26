//! Placement changes preserve identity, graph laws and per-scope indexes.

use worth_authz::{Ability, Error as Refused, GrantTarget, RebacPolicy};
use worth_home::{ForkNote, Home, MergeOptions, ReplayActor, ReplayActor::Principal};
use worth_id::{EntityId, ScopeKey};
use worth_relational::{
    cluster_of, ConflictKind, DurabilityPolicy, Error, MergeDecision, NameSpec, ReadView,
    RelationDecl, Resolutions, Schema, Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::{GraphBreach, GraphLaw, Value};

use super::fixture::{
    admit, clock, home, open, principal, text, LABEL, LENGTH, NAMES, NODE, NOTE, OWNS, READINGS,
    SCOPE,
};

const LOWER: ScopeKey = ScopeKey::DEFAULT;
const SAME: ScopeKey = ScopeKey::__from_raw_storage(u64::MAX - 63);

fn create(home: &Home) -> EntityId {
    home.act(MAIN, |tx| {
        let row = tx.create(NODE, cluster_of(SCOPE), SCOPE)?;
        tx.put(row, LABEL, vec![text("one"), Value::Int(1)])?;
        tx.put(row, NOTE, vec![text("ledger")])?;
        Ok(row)
    })
    .unwrap()
    .0
}

#[test]
fn adopting_a_move_rechecks_the_original_visibility_and_both_writes() {
    for (named, dest) in [(false, LOWER), (true, SAME)] {
        let home = home();
        let row = create(&home);
        if named {
            home.act(MAIN, |tx| {
                tx.name_entity(row, &NameSpec::new(NAMES, b"item"))
            })
            .unwrap();
        }
        let writer = principal(1);
        let edit = &[Ability::Read, Ability::Write];
        admit(&home, writer, SCOPE, edit);
        admit(&home, writer, dest, edit);
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        let mut tx = home.begin(gesture, Some(writer.into())).unwrap();
        tx.move_scope(row, dest).unwrap();
        home.commit(tx).into_result().unwrap();
        let head = home.branch(MAIN).unwrap().head();
        let refused = |needed| match home.adopt_gesture(gesture, Principal(writer.into()), None) {
            Err(Error::Authz(Refused::RowsOutOfReach { ability, .. })) => ability == needed,
            _ => false,
        };
        for scope in [SCOPE, dest] {
            admit(&home, writer, scope, &[Ability::Read]);
            assert!(refused(Ability::Write));
            admit(&home, writer, scope, edit);
        }
        // The gesture's destination is still visible and both writes remain.
        // A row the writer may not read where it stands is unknown to its
        // direct write, and refuses its adoption as unread there, as a
        // target change to it would (S8).
        admit(&home, writer, SCOPE, &[Ability::Write]);
        let mut direct = home.begin(MAIN, Some(writer.into())).unwrap();
        assert_eq!(direct.move_scope(row, dest), Err(Error::UnknownEntity(row)));
        assert!(refused(Ability::Read));
        assert_eq!(home.branch(MAIN).unwrap().head(), head);
        admit(&home, writer, SCOPE, edit);
        home.adopt_gesture(gesture, ReplayActor::Principal(writer.into()), None)
            .unwrap();
        let mut landed = home.begin(MAIN, None).unwrap();
        assert_eq!(landed.scope_of(row).unwrap(), Some(dest));
    }
}

#[test]
fn adopting_a_move_into_a_write_only_scope_preserves_the_optional_name() {
    for named in [false, true] {
        let home = home();
        let row = create(&home);
        let (writer, reader) = (principal(1), principal(2));
        admit(&home, writer, SCOPE, &[Ability::Read, Ability::Write]);
        admit(&home, writer, LOWER, &[Ability::Write]);
        admit(&home, reader, LOWER, &[Ability::Read]);
        if named {
            home.act(MAIN, |tx| {
                tx.name_entity(row, &NameSpec::new(NAMES, b"item"))
            })
            .unwrap();
        }
        let before = home.view(MAIN, writer, None).unwrap();
        let name = before.name_of(row).unwrap();
        assert_eq!(name.is_some(), named);
        let gesture = home.begin_gesture(MAIN, None).unwrap();
        let mut tx = home.begin(gesture, Some(writer.into())).unwrap();
        tx.move_scope(row, LOWER).unwrap();
        home.commit(tx).into_result().unwrap();
        assert_eq!(home.branch(MAIN).unwrap().head(), before.commit());
        let adoption = home.adopt_gesture(gesture, ReplayActor::Principal(writer.into()), None);
        assert!(adoption.is_ok(), "named={named}: {adoption:?}");
        assert!(!home.view(MAIN, writer, None).unwrap().exists(row).unwrap());
        let moved = home.view(MAIN, reader, None).unwrap();
        assert!(moved.exists(row).unwrap());
        assert_eq!(moved.name_of(row).unwrap(), name);
    }
}

#[test]
fn indexes_claims_and_names_follow_a_directory_move_in_either_key_order() {
    for scope in [LOWER, SAME, ScopeKey::__from_raw_storage(3)] {
        let home = home();
        let row = create(&home);
        let reader = principal(40);
        admit(&home, reader, scope, &[Ability::Read]);
        let old = principal(50);
        admit(&home, old, SCOPE, &[Ability::Read]);
        let (name, _) = home
            .act(MAIN, |tx| {
                tx.put(row, READINGS, vec![Value::Int(8), Value::Int(9)])?;
                tx.name_entity(row, &NameSpec::new(NAMES, b"item"))
                    .map(|pair| pair.0)
            })
            .unwrap();
        home.act(MAIN, |tx| tx.move_scope(row, scope)).unwrap();
        let view = home.view(MAIN, reader, None).unwrap();
        let left = home.view(MAIN, old, None).unwrap();
        assert_eq!(view.name_of(row).unwrap(), Some(name));
        assert!(left.name_of(row).unwrap().is_none());
        assert_eq!(
            view.ordered(LABEL, 1, Value::Int(1)..=Value::Int(1))
                .unwrap(),
            [row]
        );
        assert_eq!(
            view.rank(NOTE, &["ledger"], 5).unwrap()[0].row().entity(),
            row
        );
        assert!(left.rank(NOTE, &["ledger"], 5).unwrap().is_empty());
        assert_eq!(
            view.arena(READINGS, cluster_of(scope))
                .unwrap()
                .unwrap()
                .entities(),
            [row]
        );
        let mut tx = home.begin(MAIN, None).unwrap();
        assert_eq!(tx.get(row, LENGTH).unwrap(), Some(vec![Value::Int(3)]));
        if scope != SAME {
            assert_eq!(tx.cluster_rows(cluster_of(SCOPE)).unwrap(), 0);
        }
        let other = create(&home);
        let mut tx = home.begin(MAIN, None).unwrap();
        assert!(matches!(
            tx.move_scope(other, scope),
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ));
        assert_eq!(tx.scope_of(other).unwrap(), Some(SCOPE));
        assert_eq!(tx.get(other, NOTE).unwrap(), Some(vec![text("ledger")]));
    }
}

#[test]
fn unchanged_edges_are_checked_from_either_moving_endpoint_before_publication() {
    for (laws, expected) in [
        (vec![], GraphBreach::CrossContext),
        (
            vec![GraphLaw::CrossContext, GraphLaw::SamePartition],
            GraphBreach::SamePartition,
        ),
    ] {
        let schema = Schema::builder()
            .table(NODE)
            .policy(RebacPolicy::new())
            .relation(RelationDecl::new(OWNS, NODE, NODE).laws(&laws))
            .build()
            .unwrap();
        let home = open(&RamDisk::new(), schema, &clock());
        let ((from, to), _) = home
            .act(MAIN, |tx| {
                let a = tx.create(NODE, 1, SCOPE)?;
                let b = tx.create(NODE, 1, SCOPE)?;
                tx.relate(OWNS, a, b)?;
                Ok((a, b))
            })
            .unwrap();
        let head = home.branch(MAIN).unwrap().head();
        for row in [from, to] {
            let result = home.act(MAIN, |tx| tx.move_scope(row, LOWER));
            assert!(
                matches!(result, Err(Error::Law {law, ..}) if law == expected),
                "{result:?}"
            );
            assert_eq!(home.branch(MAIN).unwrap().head(), head);
            let mut tx = home.begin(MAIN, None).unwrap();
            assert_eq!(tx.cluster_rows(0).unwrap(), 0);
            assert_eq!(tx.targets(OWNS, from).unwrap(), [to]);
        }
        home.act(MAIN, |tx| {
            tx.move_scope(from, LOWER)?;
            tx.move_scope(to, LOWER)
        })
        .unwrap();
    }
}

#[test]
fn equal_moves_keep_independent_field_edits_against_the_original_base() {
    for dest in [LOWER, SAME] {
        let home = home();
        let reader = principal(42);
        admit(&home, reader, dest, &[Ability::Read]);
        super::governed::grant(&home, 42, &[Ability::Read], GrantTarget::Branch(MAIN));
        let row = create(&home);
        let fork = home
            .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
            .unwrap();
        home.act(fork, |tx| {
            tx.move_scope(row, dest)?;
            tx.put(row, LABEL, vec![text("second"), Value::Int(7)])
        })
        .unwrap();
        home.act(MAIN, |tx| {
            tx.put(row, NOTE, vec![text("revised")])?;
            tx.move_scope(row, dest)
        })
        .unwrap();
        home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
            .unwrap();
        let view = home.view(MAIN, reader, None).unwrap();
        let decision = |aspect| view.why_merged(row, aspect).unwrap().unwrap().decision;
        assert_eq!(decision(LABEL), MergeDecision::TookSource);
        assert_eq!(decision(NOTE), MergeDecision::KeptTarget);
        let mut tx = home.begin(MAIN, None).unwrap();
        assert_eq!(tx.scope_of(row).unwrap(), Some(dest));
        assert_eq!(tx.get(row, NOTE).unwrap(), Some(vec![text("revised")]));
        assert_eq!(tx.get(row, LENGTH).unwrap(), Some(vec![Value::Int(6)]));
    }
}

#[test]
fn divergent_moves_and_edits_require_one_placement_choice_for_the_whole_bundle() {
    for other in [None, Some(SAME), Some(ScopeKey::__from_raw_storage(3))] {
        for side in [Side::Source, Side::Target] {
            let home = home();
            let row = create(&home);
            let (name, _) = home
                .act(MAIN, |tx| {
                    tx.name_entity(row, &NameSpec::new(NAMES, b"moved"))
                        .map(|pair| pair.0)
                })
                .unwrap();
            let fork = home
                .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
                .unwrap();
            home.act(MAIN, |tx| tx.move_scope(row, LOWER)).unwrap();
            home.act(fork, |tx| match other {
                Some(scope) => tx.move_scope(row, scope),
                None => tx.put(row, READINGS, vec![Value::Int(4), Value::Int(5)]),
            })
            .unwrap();
            let preview = home.preview_merge(MAIN, fork, &Resolutions::new()).unwrap();
            assert_eq!(preview.conflicts.len(), 1);
            let conflict = &preview.conflicts[0];
            assert_eq!(
                (conflict.entity(), conflict.kind()),
                (row, ConflictKind::PlacementConflict)
            );
            let mut options = MergeOptions::default();
            options.resolutions.choose(conflict, side);
            home.merge_branch(MAIN, fork, &options, None).unwrap();
            let mut tx = home.begin(MAIN, None).unwrap();
            let wanted = if side == Side::Source {
                other.unwrap_or(SCOPE)
            } else {
                LOWER
            };
            assert_eq!(tx.scope_of(row).unwrap(), Some(wanted));
            let reader = principal(40);
            admit(&home, reader, wanted, &[Ability::Read]);
            assert_eq!(
                home.view(MAIN, reader, None).unwrap().name_of(row).unwrap(),
                Some(name)
            );
            assert_eq!(
                tx.get(row, READINGS).unwrap().is_some(),
                other.is_none() && side == Side::Source
            );
            for cluster in [0, 1, 3] {
                assert_eq!(
                    tx.cluster_rows(cluster).unwrap() != 0,
                    cluster == cluster_of(wanted)
                );
            }
        }
    }
}

#[test]
fn a_handled_move_refusal_fences_the_claim_that_selected_the_fallback() {
    use worth_relational::ConflictReason;
    for dest in [LOWER, SAME] {
        let home = home();
        let row = create(&home);
        let holder = home
            .act(MAIN, |tx| {
                let held = tx.create(NODE, cluster_of(dest), dest)?;
                tx.put(held, LABEL, vec![text("one"), Value::Int(2)])?;
                Ok(held)
            })
            .unwrap()
            .0;
        let mut pending = home.begin(MAIN, None).unwrap();
        assert!(matches!(
            pending.move_scope(row, dest),
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ));
        pending.put(row, NOTE, vec![text("fallback")]).unwrap();
        home.act(MAIN, |tx| tx.delete(holder)).unwrap();
        let result = home.commit(pending);
        assert!(
            matches!(
                result,
                worth_home::CommitOutcome::ProvenNoEffect(Error::Conflict(
                    ConflictReason::ReadSetChanged
                ))
            ),
            "{result:?}"
        );
        home.act(MAIN, |tx| {
            assert_eq!(tx.scope_of(row)?, Some(SCOPE));
            assert_eq!(tx.get(row, NOTE)?, Some(vec![text("ledger")]));
            tx.move_scope(row, dest)
        })
        .unwrap();
    }
}

#[test]
fn why_changed_reports_entry_and_omits_writes_under_a_hidden_placement() {
    for dest in [SAME, LOWER] {
        let home = home();
        let reader = principal(42);
        admit(&home, reader, dest, &[Ability::Read]);
        let row = create(&home);
        home.act(MAIN, |tx| tx.put(row, NOTE, vec![text("private")]))
            .unwrap();
        home.act(MAIN, |tx| tx.move_scope(row, dest)).unwrap();
        let entry = home.branch(MAIN).unwrap().head();
        home.act(MAIN, |tx| tx.put(row, NOTE, vec![text("current")]))
            .unwrap();
        let view = home.view(MAIN, reader, None).unwrap();
        assert_eq!(
            view.why_changed(row, NOTE, 10).unwrap(),
            [view.commit(), entry]
        );
        assert_eq!(view.why_changed(row, NOTE, 1).unwrap(), [view.commit()]);
    }
}

/// The reader sees the last edit and both placements of the same row.
fn visible_move(dest: ScopeKey) -> (ReadView, ReadView, EntityId) {
    let home = home();
    let reader = principal(42);
    for scope in [SCOPE, dest] {
        admit(&home, reader, scope, &[Ability::Read]);
    }
    let row = create(&home);
    home.act(MAIN, |tx| tx.put(row, NOTE, vec![text("revised")]))
        .unwrap();
    let before = home.view(MAIN, reader, None).unwrap();
    home.act(MAIN, |tx| tx.move_scope(row, dest)).unwrap();
    let after = home.view(MAIN, reader, None).unwrap();
    assert_ne!(before.commit(), after.commit());
    (before, after, row)
}

#[test]
fn diff_from_omits_a_move_when_both_placements_disclose_the_same_fields() {
    for dest in [SAME, LOWER] {
        let (before, after, _) = visible_move(dest);
        let diff = after.diff_from(&before).unwrap();
        assert!(diff.is_empty(), "{diff:?}");
    }
}

#[test]
fn why_changed_skips_a_visible_move_and_returns_the_last_field_edit() {
    for dest in [SAME, LOWER] {
        let (before, after, row) = visible_move(dest);
        assert_eq!(after.why_changed(row, NOTE, 1).unwrap(), [before.commit()]);
    }
}
