//! A replay is judged by the laws of the branch it lands on, over what it
//! lands there: a cherry-pick, a revert or a gesture adoption joining two
//! lawful histories into an unlawful graph is refused, and the branch
//! keeps its head; a row the branch still holds as the replayed commit
//! left it, the same write, replays under its law like any other. None
//! escalates a manual field (see `manual_resolution`).

use worth_home::{ForkNote, Home, Receipt, ReplayActor};
use worth_id::{BranchId, CommitId, EntityId};
use worth_relational::{DurabilityPolicy, Error, MAIN};
use worth_value::GraphBreach;

use super::fixture::{home, label, NODE, OWNS, SCOPE};
use super::law_parity::{self, ints, put, FILLER, LATEST};

/// Two nodes on `MAIN`.
fn pair(home: &Home) -> (EntityId, EntityId) {
    home.act(MAIN, |tx| Ok((label(tx, "a", 1), label(tx, "b", 1))))
        .unwrap()
        .0
}

fn fork(home: &Home) -> BranchId {
    home.fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap()
}

/// The commit on `branch` relating (or unrelating) `from` to `to`.
fn owns(home: &Home, branch: BranchId, (from, to): (EntityId, EntityId), kept: bool) -> CommitId {
    home.act(branch, |tx| match kept {
        true => tx.relate(OWNS, from, to),
        false => tx.unrelate(OWNS, from, to),
    })
    .unwrap();
    home.branch(branch).unwrap().head()
}

/// Asserts `outcome` is refused as a cycle and `MAIN` still at `head`.
fn refused_as_a_cycle(home: &Home, outcome: Result<Receipt, Error>, head: CommitId) {
    assert!(
        matches!(
            outcome,
            Err(Error::Law {
                law: GraphBreach::Acyclicity,
                ..
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(home.branch(MAIN).unwrap().head(), head);
}

#[test]
fn a_cherry_pick_closing_a_cycle_on_its_target_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    let feature = fork(&home);
    let picked = owns(&home, feature, (a, b), true);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.cherry_pick(MAIN, picked, ReplayActor::System, None);
    refused_as_a_cycle(&home, outcome, head);
}

#[test]
fn a_revert_restoring_an_edge_that_closes_a_cycle_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    owns(&home, MAIN, (a, b), true);
    let unrelated = owns(&home, MAIN, (a, b), false);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.revert_commit(MAIN, unrelated, ReplayActor::System, None);
    refused_as_a_cycle(&home, outcome, head);
}

#[test]
fn adopting_a_gesture_that_closes_a_cycle_with_its_branch_is_refused() {
    let home = home();
    let (a, b) = pair(&home);
    let gesture = home.begin_gesture(MAIN, None).unwrap();
    owns(&home, gesture, (a, b), true);
    let head = owns(&home, MAIN, (b, a), true);
    let outcome = home.adopt_gesture(gesture, ReplayActor::System, None);
    refused_as_a_cycle(&home, outcome, head);
}

/// A node on `MAIN` holding a last-writer-wins row, and the commit that
/// wrote it.
fn latest(home: &Home) -> (EntityId, CommitId) {
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    put(home, MAIN, node, LATEST, ints(&[1]));
    (node, home.branch(MAIN).unwrap().head())
}

fn holds_latest(home: &Home, node: EntityId) -> bool {
    let row = home.begin(MAIN, None).unwrap().get(node, LATEST).unwrap();
    row.is_some()
}

#[test]
fn reverting_a_last_writer_wins_insert_removes_the_row_it_wrote() {
    let home = law_parity::home();
    let (node, inserted) = latest(&home);
    put(&home, MAIN, node, FILLER, ints(&[1]));
    home.revert_commit(MAIN, inserted, ReplayActor::System, None)
        .unwrap();
    assert!(!holds_latest(&home, node));
}

#[test]
fn cherry_picking_a_last_writer_wins_removal_removes_the_row_still_held() {
    let home = law_parity::home();
    let (node, _) = latest(&home);
    let feature = fork(&home);
    home.act(feature, |tx| tx.remove(node, LATEST)).unwrap();
    let removed = home.branch(feature).unwrap().head();
    home.cherry_pick(MAIN, removed, ReplayActor::System, None)
        .unwrap();
    assert!(!holds_latest(&home, node));
}

#[test]
fn directed_history_requires_membership_and_a_first_parent() {
    use super::fixture::{clock, open, LABEL, NOTE};
    use super::reviewed_revert::{self as reviewed, WHO};
    use worth_value::Value;
    let home = open(&worth_store::RamDisk::new(), reviewed::schema(), &clock());
    let root = home.branch(MAIN).unwrap().head();
    let row = reviewed::seed(&home);
    let review = |id| home.review_revert(MAIN, id, WHO.into());
    assert!(matches!(review(root), Err(Error::Schema(_))));
    let branch = fork(&home);
    let foreign = home
        .act(branch, |tx| tx.put(row, LABEL, vec![Value::Int(3)]))
        .unwrap()
        .1
        .commit()
        .unwrap();
    assert!(matches!(review(foreign), Err(Error::UnknownCommit(_))));
    let picked = home
        .cherry_pick(MAIN, foreign, ReplayActor::System, None)
        .unwrap()
        .commit()
        .unwrap();
    home.act(MAIN, |tx| tx.put(row, NOTE, vec![Value::Int(9)]))
        .unwrap();
    home.land_revert(
        MAIN,
        WHO.into(),
        review(picked).unwrap().inspect(&home, None).unwrap(),
    )
    .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(row, LABEL).unwrap(), Some(vec![Value::Int(2)]));
    assert_eq!(tx.get(row, NOTE).unwrap(), Some(vec![Value::Int(9)]));
}

#[test]
fn directed_history_restores_deleted_bundle_as_a_unit() {
    use super::fixture::{clock, open, LABEL, NOTE};
    use super::reviewed_revert::{self as reviewed, WHO};
    use worth_value::Value;
    let home = open(&worth_store::RamDisk::new(), reviewed::schema(), &clock());
    let row = reviewed::seed(&home);
    let selected = home
        .act(MAIN, |tx| {
            tx.put(row, LABEL, vec![Value::Int(3)])?;
            tx.put(row, NOTE, vec![Value::Int(8)])
        })
        .unwrap()
        .1
        .commit()
        .unwrap();
    home.act(MAIN, |tx| tx.delete(row)).unwrap();
    let r = home.review_revert(MAIN, selected, WHO.into()).unwrap();
    assert!(r.conflicts().len() >= 2);
    let restore = r
        .choose(&home, &r.conflicts()[0], worth_relational::Side::Source)
        .unwrap();
    assert!(restore.conflicts().is_empty());
    home.land_revert(MAIN, WHO.into(), restore.inspect(&home, None).unwrap())
        .unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert_eq!(tx.get(row, LABEL).unwrap(), Some(vec![Value::Int(2)]));
    assert_eq!(tx.get(row, NOTE).unwrap(), Some(vec![Value::Int(0)]));
}

#[test]
fn directed_history_restores_retired_name_without_allocating_a_new_holder() {
    use super::fixture::{clock, open, NAMES};
    use super::reviewed_revert::{self as reviewed, WHO};
    use worth_relational::{NameInput, NameSelection, NameSpec, NamingBatch, ResolvedName};
    let home = open(&worth_store::RamDisk::new(), reviewed::schema(), &clock());
    reviewed::seed(&home);
    let ((entity, name, _), _) = home
        .act(MAIN, |tx| {
            tx.create_named(
                NODE,
                0,
                worth_id::ScopeKey::DEFAULT,
                &NameSpec::new(NAMES, b"named"),
            )
        })
        .unwrap();
    let mut batch = NamingBatch::new();
    batch.retire(NameInput::Existing(name));
    let retired = home
        .act(MAIN, |tx| tx.name(&batch))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let r = home.review_revert(MAIN, retired, WHO.into()).unwrap();
    let shown = r.inspect(&home, None).unwrap();
    assert_eq!(
        shown.view(WHO).unwrap().name_of(entity).unwrap(),
        Some(name)
    );
    home.land_revert(MAIN, WHO.into(), shown).unwrap();
    assert_eq!(
        home.view(MAIN, WHO, None)
            .unwrap()
            .resolve(name, NameSelection::Exact)
            .unwrap(),
        ResolvedName::Exact(entity)
    );
}

#[test]
fn directed_history_reverses_only_merge_contribution_then_reapplies() {
    use super::fixture::{clock, open, LABEL, NOTE};
    use super::reviewed_revert::{self as reviewed, WHO};
    use worth_value::Value;
    let home = open(&worth_store::RamDisk::new(), reviewed::schema(), &clock());
    let row = reviewed::seed(&home);
    let source = fork(&home);
    home.act(source, |tx| tx.put(row, LABEL, vec![Value::Int(3)]))
        .unwrap();
    let first = home
        .act(MAIN, |tx| tx.put(row, NOTE, vec![Value::Int(8)]))
        .unwrap()
        .1
        .commit()
        .unwrap();
    let selected = home
        .merge_branch(MAIN, source, &worth_home::MergeOptions::default(), None)
        .unwrap()
        .commit()
        .unwrap();
    home.act(MAIN, |tx| tx.put(row, NOTE, vec![Value::Int(9)]))
        .unwrap();
    let r = home.review_revert(MAIN, selected, WHO.into()).unwrap();
    assert_eq!(r.before(), first);
    home.land_revert(MAIN, WHO.into(), r.inspect(&home, None).unwrap())
        .unwrap();
    let check = |x| {
        let mut tx = home.begin(MAIN, None).unwrap();
        assert_eq!(tx.get(row, LABEL).unwrap(), Some(vec![Value::Int(x)]));
        assert_eq!(tx.get(row, NOTE).unwrap(), Some(vec![Value::Int(9)]));
    };
    check(2);
    home.reapply_undone_merge(MAIN, selected, ReplayActor::System, None)
        .unwrap();
    check(3);
}
