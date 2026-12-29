//! Every declared field is its own aspect, merged against the base by the
//! law its aspect declares: edits of different fields both land, resolving
//! one field's conflict leaves a sibling's clean edit standing, a cleared
//! field stays cleared, and last-writer-wins, additive-set and
//! prefer-richer aspects merge through their proved kernels — in a branch
//! merge and in a gesture adoption alike.

use worth_authz::FieldPolicy;
use worth_home::{ForkNote, Home, MergeOptions, ReplayActor};
use worth_id::{BranchId, EntityId, SchemaAspectId};
use worth_relational::{
    AspectDecl, ConflictKind, DurabilityPolicy, Error, MergeLaw, Resolutions, Schema, Side, MAIN,
};
use worth_store::RamDisk;
use worth_value::Value;

use super::fixture::unbounded_work;
use super::fixture::{clock, open, NODE, SCOPE};

const TITLE: SchemaAspectId = SchemaAspectId::new(1);
const RANK: SchemaAspectId = SchemaAspectId::new(2);
const LATEST: SchemaAspectId = SchemaAspectId::new(3);
const TAGS: SchemaAspectId = SchemaAspectId::new(4);
const NOTE: SchemaAspectId = SchemaAspectId::new(5);
const MEMO: SchemaAspectId = SchemaAspectId::new(6);

fn home() -> Home {
    let field = |id, merge| AspectDecl::fields(id, NODE, &[FieldPolicy::Open]).merged(merge);
    let schema = Schema::builder()
        .table(NODE)
        .aspect(field(TITLE, MergeLaw::ThreeWay))
        .aspect(field(RANK, MergeLaw::ThreeWay))
        .aspect(field(LATEST, MergeLaw::LastWriterWins))
        .aspect(AspectDecl::fields(TAGS, NODE, &[FieldPolicy::Open]).merged(MergeLaw::AdditiveSet))
        .aspect(field(NOTE, MergeLaw::PreferRicher))
        .aspect(field(MEMO, MergeLaw::ThreeWay))
        .build()
        .expect("the schema is valid");
    open(&RamDisk::new(), schema, &clock())
}

fn int(value: i64) -> Value {
    Value::Int(value)
}

fn node(home: &Home) -> EntityId {
    home.act(MAIN, |tx| {
        let node = tx.create(NODE, 0, SCOPE)?;
        tx.put(node, TITLE, vec![int(1)])?;
        tx.put(node, RANK, vec![int(1)])?;
        Ok(node)
    })
    .unwrap()
    .0
}

fn put(home: &Home, branch: BranchId, node: EntityId, aspect: SchemaAspectId, cell: Vec<Value>) {
    home.act(branch, |tx| tx.put(node, aspect, cell)).unwrap();
}

fn read(home: &Home, node: EntityId, aspect: SchemaAspectId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, aspect).unwrap()
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

fn merge(home: &Home, from: BranchId, resolutions: Resolutions) {
    let options = MergeOptions {
        resolutions,
        ..MergeOptions::default()
    };
    home.merge_branch(MAIN, from, &options, None).unwrap();
}

#[test]
fn edits_of_different_fields_both_land() {
    let home = home();
    let node = node(&home);
    let fork = fork(&home);
    put(&home, MAIN, node, RANK, vec![int(2)]);
    put(&home, fork, node, TITLE, vec![int(7)]);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert!(preview.conflicts.is_empty());
    merge(&home, fork, Resolutions::new());
    assert_eq!(read(&home, node, TITLE), Some(vec![int(7)]));
    assert_eq!(read(&home, node, RANK), Some(vec![int(2)]));
}

#[test]
fn a_reviewed_merge_refuses_a_source_save_between_admission_and_publication() {
    let home = home();
    let node = node(&home);
    let source = fork(&home);
    put(&home, MAIN, node, RANK, vec![int(2)]);
    put(&home, source, node, TITLE, vec![int(7)]);
    let preview = home
        .preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let options = MergeOptions {
        expected: Some(preview.proposal.digest()),
        ..MergeOptions::default()
    };
    // Commit notes run after the merge gate, before acquiring both lanes.
    let result = home.merge_branch(
        MAIN,
        source,
        &options,
        Some(&mut |_| {
            put(&home, source, node, TITLE, vec![int(8)]);
            Ok(())
        }),
    );
    assert!(matches!(result, Err(Error::MergePlanChanged)));
    assert_eq!(read(&home, node, TITLE), Some(vec![int(1)]));
    assert_eq!(read(&home, node, RANK), Some(vec![int(2)]));
    let fresh = home
        .preview_merge(MAIN, source, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_ne!(preview.proposal.digest(), fresh.proposal.digest());
}

#[test]
fn resolving_one_fields_conflict_keeps_a_siblings_clean_edit() {
    let home = home();
    let node = node(&home);
    let fork = fork(&home);
    put(&home, MAIN, node, TITLE, vec![int(3)]);
    put(&home, MAIN, node, RANK, vec![int(9)]);
    put(&home, fork, node, TITLE, vec![int(4)]);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::BothModified);
    assert_eq!(preview.conflicts[0].aspect(), TITLE);
    let mut resolutions = Resolutions::new();
    resolutions.choose_aspect(node, TITLE, Side::Source);
    merge(&home, fork, resolutions);
    assert_eq!(read(&home, node, TITLE), Some(vec![int(4)]));
    assert_eq!(read(&home, node, RANK), Some(vec![int(9)]));
}

#[test]
fn a_cleared_field_stays_cleared_beside_a_sibling_edit() {
    let home = home();
    let node = node(&home);
    let fork = fork(&home);
    put(&home, fork, node, TITLE, Vec::new());
    put(&home, MAIN, node, RANK, vec![int(5)]);
    merge(&home, fork, Resolutions::new());
    assert_eq!(read(&home, node, TITLE), Some(Vec::new()));
    assert_eq!(read(&home, node, RANK), Some(vec![int(5)]));
}

#[test]
fn a_gesture_adoption_merges_field_by_field_with_its_moved_parent() {
    let home = home();
    let node = node(&home);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    put(&home, gesture, node, TITLE, vec![int(8)]);
    put(&home, MAIN, node, RANK, vec![int(7)]);
    home.adopt_gesture(gesture, ReplayActor::System, None)
        .unwrap();
    assert_eq!(read(&home, node, TITLE), Some(vec![int(8)]));
    assert_eq!(read(&home, node, RANK), Some(vec![int(7)]));
}

#[test]
fn last_writer_wins_keeps_the_later_logical_write_either_way() {
    let merged = |into_main: bool| {
        let home = home();
        let node = node(&home);
        let fork = fork(&home);
        put(&home, MAIN, node, LATEST, vec![int(1)]);
        for value in [2, 3, 4] {
            put(&home, fork, node, LATEST, vec![int(value)]);
        }
        let (target, source) = if into_main {
            (MAIN, fork)
        } else {
            (fork, MAIN)
        };
        home.merge_branch(target, source, &MergeOptions::default(), None)
            .unwrap();
        home.begin(target, None).unwrap().get(node, LATEST).unwrap()
    };
    assert_eq!(merged(true), Some(vec![int(4)]));
    assert_eq!(merged(false), Some(vec![int(4)]));
}

#[test]
fn an_additive_set_keeps_concurrent_adds_and_a_one_sided_removal() {
    let home = home();
    let node = node(&home);
    put(&home, MAIN, node, TAGS, vec![int(1)]);
    let fork = fork(&home);
    put(&home, MAIN, node, TAGS, vec![int(1), int(2)]);
    put(&home, fork, node, TAGS, vec![int(3)]);
    merge(&home, fork, Resolutions::new());
    let tags = read(&home, node, TAGS).unwrap();
    assert_eq!(tags.len(), 2);
    assert!(tags.contains(&int(2)) && tags.contains(&int(3)));
}

#[test]
fn prefer_richer_lets_a_value_beat_a_clear_and_conflicts_on_two_values() {
    let home = home();
    let node = node(&home);
    let fork = fork(&home);
    put(&home, MAIN, node, NOTE, Vec::new());
    put(&home, fork, node, NOTE, vec![int(6)]);
    merge(&home, fork, Resolutions::new());
    assert_eq!(read(&home, node, NOTE), Some(vec![int(6)]));
    let fork = self::fork(&home);
    put(&home, MAIN, node, NOTE, vec![int(7)]);
    put(&home, fork, node, NOTE, vec![int(8)]);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(preview.conflicts.len(), 1);
    assert_eq!(preview.conflicts[0].kind(), ConflictKind::BothModified);
}

#[test]
fn a_modify_delete_resolves_toward_either_side() {
    for (side, kept) in [(Side::Target, true), (Side::Source, false)] {
        let home = home();
        let node = node(&home);
        let fork = fork(&home);
        put(&home, MAIN, node, TITLE, vec![int(5)]);
        home.act(fork, |tx| tx.delete(node).map(drop)).unwrap();
        let preview = home
            .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
            .unwrap();
        let conflict = preview.conflicts.iter().find(|c| c.aspect() == TITLE);
        assert_eq!(conflict.map(|c| c.kind()), Some(ConflictKind::ModifyDelete));
        let mut resolutions = Resolutions::new();
        resolutions.choose_aspect(node, TITLE, side);
        merge(&home, fork, resolutions);
        let mut view = home.begin(MAIN, None).unwrap();
        assert_eq!(view.exists(node).unwrap(), kept);
        if kept {
            assert_eq!(view.get(node, TITLE).unwrap(), Some(vec![int(5)]));
            assert!(view.get(node, RANK).unwrap().is_some());
        }
    }
}

#[test]
fn a_merge_commit_takes_a_clock_past_both_parents() {
    let home = home();
    let node = node(&home);
    let fork = fork(&home);
    for value in 2..7 {
        put(&home, fork, node, RANK, vec![int(value)]);
    }
    put(&home, MAIN, node, TITLE, vec![int(2)]);
    let fork_clock = home.begin(fork, None).unwrap().commit_clock().unwrap();
    merge(&home, fork, Resolutions::new());
    let main_clock = home.begin(MAIN, None).unwrap().commit_clock().unwrap();
    assert_eq!(main_clock, fork_clock + 1);
}

#[test]
fn a_merge_restamps_a_kept_target_the_source_wrote_and_removed_since_the_base() {
    let home = home();
    let node = node(&home);
    let writer = fork(&home);
    put(&home, writer, node, MEMO, vec![int(5)]);
    // A second fork remembers the writer's [5], then the writer removes it.
    let later = (home.fork(writer, DurabilityPolicy::PowerLossDurable, ForkNote::None)).unwrap();
    home.act(writer, |tx| tx.remove(node, MEMO)).unwrap();
    // Main writes [9] at the clock the writer's [5] was stamped with.
    put(&home, MAIN, node, MEMO, vec![int(9)]);
    merge(&home, writer, Resolutions::new());
    assert_eq!(read(&home, node, MEMO), Some(vec![int(9)]));
    // Against the remembered [5], main's [9] is a change, not the base.
    put(&home, later, node, MEMO, vec![int(7)]);
    let preview = home
        .preview_merge(MAIN, later, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let conflict = preview.conflicts.iter().find(|c| c.aspect() == MEMO);
    assert_eq!(conflict.map(|c| c.kind()), Some(ConflictKind::BothModified));
}

#[test]
fn a_reapplied_merge_restamps_a_kept_target_as_the_merge_did() {
    let home = home();
    let node = node(&home);
    let writer = fork(&home);
    put(&home, writer, node, MEMO, vec![int(5)]);
    let later = (home.fork(writer, DurabilityPolicy::PowerLossDurable, ForkNote::None)).unwrap();
    home.act(writer, |tx| tx.remove(node, MEMO)).unwrap();
    put(&home, MAIN, node, MEMO, vec![int(9)]);
    merge(&home, writer, Resolutions::new());
    let merged = home.branch(MAIN).unwrap().head();
    home.undo(&home.expected_head(MAIN).unwrap(), None).unwrap();
    home.reapply_undone_merge(MAIN, merged, ReplayActor::System, None)
        .unwrap();
    assert_eq!(read(&home, node, MEMO), Some(vec![int(9)]));
    // The reapplied merge joins the writer's history again: against the
    // remembered [5], main's [9] is still a change, not the base.
    put(&home, later, node, MEMO, vec![int(7)]);
    let preview = home
        .preview_merge(MAIN, later, &Resolutions::new(), &unbounded_work())
        .unwrap();
    let conflict = preview.conflicts.iter().find(|c| c.aspect() == MEMO);
    assert_eq!(conflict.map(|c| c.kind()), Some(ConflictKind::BothModified));
}
