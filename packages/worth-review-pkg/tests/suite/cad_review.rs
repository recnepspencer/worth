//! End to end: a CAD drag lands on a review branch as one gesture (sixty
//! drag commits, no sync; one sync to adopt), concurrent edits on main
//! meet it field by field — a different field of one row merges, the same
//! field conflicts — the reviewer resolves the conflicts, seals the plan,
//! approves it from their own session and it lands compare-and-swap.

use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, BoundedString, BoundedVec, BranchAuthorization, BranchProtection,
    EntityId, EntityRef, RebacPolicy, Rights, ScopeKey, Timestamp, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    Acted, Conflict, Draft, Grant, GrantTarget, Home, HomeId, Resolution, Run, Session, Side,
    SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, Media, RamDisk, RamMedia};
use worth_review_pkg::{Error, ReviewCandidate};

#[derive(WorthEntity)]
#[worth(name = "cad.part")]
pub struct Part {
    pub name: BoundedString<64>,
    pub x: i64,
    pub y: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "cad.part_op")]
#[repr(u8)]
pub enum PartOp {
    Insert {
        name: BoundedString<64>,
        x: i64,
        y: i64,
    } = 0,
    SetX {
        part: EntityRef<Part>,
        x: i64,
    } = 1,
    SetY {
        part: EntityRef<Part>,
        y: i64,
    } = 2,
}

/// Edits parts.
#[worth_query_host::action(name = "cad.edit", writes(Part))]
pub fn edit(
    d: &mut Draft<'_, Cad, Edit>,
    ops: BoundedVec<PartOp, 16>,
) -> Result<Vec<EntityRef<Part>>, worth_query_host::Error> {
    let mut created = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            PartOp::Insert { name, x, y } => created.push(d.insert(Part { name, x, y })?),
            PartOp::SetX { part, x } => d.set(part, Part::X, x)?,
            PartOp::SetY { part, y } => d.set(part, Part::Y, y)?,
        }
    }
    Ok(created)
}

worth_program! {
    pub struct Cad;
    name: "cad.review",


    declare: [Part, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What a designer may do on the branch it designs on: enter it, commit to
/// it and merge into it. Its rows' rights come from their scope.
pub(super) const DESIGNING: &[Ability] = &[
    Ability::Read,
    Ability::Enter,
    Ability::Commit,
    Ability::Fork,
    Ability::Merge,
];
/// What a reviewer may do on the branch: enter it and approve a merge.
const REVIEWING: &[Ability] = &[Ability::Enter, Ability::Approve];

pub(super) fn grant<P: worth_query_decl::WorthProgram>(
    home: &Home<P>,
    name: &str,
    abilities: &[Ability],
    target: GrantTarget,
) -> EntityId {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    let id = worth_query_host::grant_named(format!("{name}/{target:?}").as_bytes());
    home.govern(|tx| tx.grant(&Grant::allow(id, who, Rights::of(abilities), target)))
        .unwrap();
    who
}

fn insert_op(name: &str, x: i64, y: i64) -> PartOp {
    PartOp::Insert {
        name: BoundedString::new(name).unwrap(),
        x,
        y,
    }
}

fn edit_ops(ops: Vec<PartOp>) -> Edit {
    Edit {
        ops: BoundedVec::new(ops).unwrap(),
    }
}

#[test]
fn reviewed_gesture_lands_after_three_resolved_conflicts_and_one_approval() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let media = RamMedia::new(&RamDisk::new());
    let counters = media.observer();
    let (home, _) = HomeBuilder::<Cad>::new(
        media,
        HomeConfig::new(HomeId::from_bytes([3; 16]), clock, CursorKey::new([3; 32])),
    )
    .open()
    .unwrap();
    let rows = GrantTarget::Scope(ScopeKey::DEFAULT);
    let designer = grant(
        &home,
        "designer",
        &[Ability::Read, Ability::Write, Ability::Merge],
        rows,
    );
    grant(&home, "designer", DESIGNING, GrantTarget::Branch(MAIN));
    let reviewer = grant(&home, "reviewer", &[Ability::Read], rows);
    grant(&home, "reviewer", REVIEWING, GrantTarget::Branch(MAIN));
    let admin = grant(
        &home,
        "admin",
        &[Ability::Enter, Ability::Protect],
        GrantTarget::Branch(MAIN),
    );
    home.session(admin)
        .unwrap()
        .branches()
        .protect(MAIN, BranchProtection::open().require_distinct_approver())
        .unwrap();

    let main = home.session(designer).unwrap();
    let created = main
        .act(Run::fresh(edit_ops(vec![
            insert_op("a", 0, 0),
            insert_op("b", 0, 0),
            insert_op("c", 0, 0),
        ])))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    let [a, b, c]: [_; 3] = created.try_into().unwrap();
    let drag = home.session(designer).unwrap();
    let review = drag.branches().create("review/drag-a").unwrap();
    drag.branches().switch(review).unwrap();

    let gesture = drag.begin_gesture().unwrap();
    let before = counters.snapshot();
    for x in 1..=60 {
        gesture
            .act(Run::fresh(edit_ops(vec![PartOp::SetX { part: a, x }])))
            .and_then(Acted::executed)
            .unwrap();
    }
    assert_eq!(
        counters.snapshot().since(&before).syncs(),
        0,
        "sixty drag commits sync nothing"
    );
    let before = counters.snapshot();
    gesture.adopt(None).unwrap();
    let spent = counters.snapshot().since(&before);
    assert_eq!(
        (spent.syncs(), spent.atomic_replaces),
        (2, 0),
        "adopting the gesture settles in one commit (WAL + ping-pong durable_tail sync, zero atomic replaces)"
    );
    drag.act(Run::fresh(edit_ops(vec![
        PartOp::SetY { part: b, y: 2 },
        PartOp::SetY { part: c, y: 3 },
    ])))
    .and_then(Acted::executed)
    .unwrap();
    main.act(Run::fresh(edit_ops(vec![
        PartOp::SetY { part: a, y: -1 },
        PartOp::SetY { part: b, y: -2 },
        PartOp::SetY { part: c, y: -3 },
    ])))
    .and_then(Acted::executed)
    .unwrap();

    let mut candidate = ReviewCandidate::open(&main, &drag).unwrap();
    assert_eq!(candidate.author(), designer, "the author is the proposer");
    let conflicts = candidate.conflicts();
    assert_eq!(conflicts.len(), 2, "{conflicts:?}");
    assert!(conflicts
        .iter()
        .all(|row| matches!(row.conflict, Conflict::Field { .. }) && row.row == Some("cad.part")));
    assert!(matches!(
        candidate.seal(),
        Err(Error::Unresolved { remaining: 2 })
    ));
    candidate.resolve(b.id(), Side::Target).unwrap();
    candidate.save(&main).unwrap();
    let mut candidate = ReviewCandidate::open(&main, &drag).unwrap();
    let saved = candidate.conflicts();
    assert_eq!(
        saved
            .iter()
            .find(|r| r.entity() == b.id())
            .unwrap()
            .resolution,
        Some(Resolution::Side(Side::Target))
    );
    assert_eq!(
        saved
            .iter()
            .find(|r| r.entity() == c.id())
            .unwrap()
            .resolution,
        None
    );
    candidate.resolve(c.id(), Side::Source).unwrap();
    candidate.save(&main).unwrap();
    let digest = candidate.seal().unwrap();
    assert_eq!(candidate.sealed(), Some(digest));
    assert!(matches!(candidate.approve(&main), Err(Error::SelfApproval)));
    assert!(matches!(candidate.merge(&main), Err(Error::NotApproved)));
    candidate.approve(&home.session(reviewer).unwrap()).unwrap();
    candidate.merge(&main).unwrap();

    let landed = |id| main.pin().unwrap().row(id).unwrap();
    assert_eq!(
        (landed(a).x, landed(a).y),
        (60, -1),
        "a keeps the reviewed drag and main's edit of another field"
    );
    assert_eq!(landed(b).y, -2, "b keeps main's edit");
    assert_eq!(landed(c).y, 3, "c keeps the review's edit");
}

fn conflicting_edits() -> (Session<Cad>, Session<Cad>, Session<Cad>, EntityRef<Part>) {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1)));
    let (home, _) = HomeBuilder::<Cad>::new(
        RamMedia::new(&RamDisk::new()),
        HomeConfig::new(HomeId::from_bytes([4; 16]), clock, CursorKey::new([4; 32])),
    )
    .open()
    .unwrap();
    let rows = GrantTarget::Scope(ScopeKey::DEFAULT);
    let designer = grant(&home, "designer", &[Ability::Read, Ability::Write], rows);
    grant(&home, "designer", DESIGNING, GrantTarget::Branch(MAIN));
    let reviewer = grant(&home, "reviewer", &[Ability::Read], rows);
    grant(&home, "reviewer", REVIEWING, GrantTarget::Branch(MAIN));
    let main = home.session(designer).unwrap();
    let (created, _) = main
        .act(Run::fresh(edit_ops(vec![insert_op("a", 0, 0)])))
        .and_then(Acted::executed)
        .unwrap();
    let [a]: [_; 1] = created.try_into().unwrap();
    let side = home.session(designer).unwrap();
    let review = side.branches().create("review/a").unwrap();
    side.branches().switch(review).unwrap();
    side.act(Run::fresh(edit_ops(vec![PartOp::SetX { part: a, x: 1 }])))
        .and_then(Acted::executed)
        .unwrap();
    main.act(Run::fresh(edit_ops(vec![PartOp::SetX { part: a, x: 2 }])))
        .and_then(Acted::executed)
        .unwrap();
    (home.session(reviewer).unwrap(), main, side, a)
}

#[test]
fn a_saved_review_can_be_replaced_after_the_source_moves() {
    let (_, main, side, a) = conflicting_edits();
    let mut candidate = ReviewCandidate::open(&main, &side).unwrap();
    candidate.resolve(a.id(), Side::Source).unwrap();
    candidate.save(&main).unwrap();

    side.act(Run::fresh(edit_ops(vec![PartOp::SetX { part: a, x: 3 }])))
        .and_then(Acted::executed)
        .unwrap();
    let mut fresh = ReviewCandidate::open(&main, &side).unwrap();
    assert_eq!(fresh.conflicts().first().unwrap().resolution, None);
    fresh.resolve(a.id(), Side::Target).unwrap();
    fresh.save(&main).unwrap();
    let resumed = ReviewCandidate::open(&main, &side).unwrap();
    assert_eq!(
        resumed.conflicts().first().unwrap().resolution,
        Some(Resolution::Side(Side::Target))
    );
}

#[test]
fn a_plan_that_moved_after_its_seal_does_not_land() {
    let (reviewer, main, side, a) = conflicting_edits();
    let review = side.branch().unwrap();
    let mut candidate = ReviewCandidate::open(&main, &side).unwrap();
    assert_eq!(candidate.source(), review);
    candidate.resolve(a.id(), Side::Source).unwrap();
    candidate.seal().unwrap();
    candidate.approve(&reviewer).unwrap();
    side.act(Run::fresh(edit_ops(vec![PartOp::SetY { part: a, y: 9 }])))
        .and_then(Acted::executed)
        .unwrap();
    assert!(
        matches!(candidate.merge(&main), Err(Error::Host(_))),
        "the source moved after the seal"
    );
    assert_eq!(main.pin().unwrap().row(a).unwrap().x, 2);
}
