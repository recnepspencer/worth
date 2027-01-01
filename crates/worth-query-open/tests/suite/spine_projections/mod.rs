//! Unique keys and composite index aspects are projections the spine
//! settles from the fields each transition leaves: a merge, pick or
//! revert joins only the fields, and the key, interval and joined text
//! follow the merged fields, never a side's stale projection.

mod composite_unique_merge;
mod hidden_key_holders;
mod interval_and_text_merge;
mod reopened_projections;
mod replay_parity;
mod restored_rows;
mod undisclosed_projections;

use worth_query_decl::lowering::{Declares, Entity, ProgramScope};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    ScopeKey, WorthAction, WorthBinaryValue, WorthEntity, WorthIndex,
};
use worth_query_host::{
    BranchId, CommitId, Conflict, Draft, Error, Home, InstalledAction, Session, SnapshotRead, MAIN,
};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};
use worth_value::GraphBreach;

use super::fixture::{clock, principal, text, EDITOR, HOME};

/// A slot: an optional composite key, an interval and two texts.
#[derive(WorthEntity)]
#[worth(name = "slate.slot", unique(a, b))]
pub struct Slot {
    pub a: Option<i64>,
    pub b: Option<i64>,
    pub start: i64,
    pub end: i64,
    pub title: BoundedString<32>,
    pub body: BoundedString<64>,
}

/// A badge: a key whose second part only some readers see, and a share
/// computed from both parts (refused where they are equal).
#[derive(WorthEntity)]
#[worth(name = "slate.badge", unique(holder, code))]
pub struct Badge {
    pub holder: i64,
    #[worth(sensitive)]
    pub code: i64,
    pub label: BoundedString<32>,
    #[worth(sensitive, derived = "100 / (code - holder)")]
    pub share: i64,
}

#[derive(worth_query_decl::WorthIndex)]
#[worth(name = "slate.spans", on = Slot, interval(start, end))]
pub struct Spans;

#[derive(WorthIndex)]
#[worth(name = "slate.texts", on = Slot, bm25(title, body))]
pub struct Texts;

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "slate.op")]
#[repr(u8)]
pub enum SlateOp {
    InsertSlot {
        a: Option<i64>,
        b: Option<i64>,
        start: i64,
        end: i64,
        title: BoundedString<32>,
        body: BoundedString<64>,
    } = 1,
    InsertSlotInScope {
        scope: u64,
        a: Option<i64>,
        b: Option<i64>,
        start: i64,
        end: i64,
        title: BoundedString<32>,
        body: BoundedString<64>,
    } = 2,
    SetSlotA {
        row: EntityRef<Slot>,
        value: Option<i64>,
    } = 3,
    SetSlotB {
        row: EntityRef<Slot>,
        value: Option<i64>,
    } = 4,
    SetSlotStart {
        row: EntityRef<Slot>,
        value: i64,
    } = 5,
    SetSlotEnd {
        row: EntityRef<Slot>,
        value: i64,
    } = 6,
    SetSlotTitle {
        row: EntityRef<Slot>,
        value: BoundedString<32>,
    } = 7,
    SetSlotBody {
        row: EntityRef<Slot>,
        value: BoundedString<64>,
    } = 8,
    DeleteSlot {
        row: EntityRef<Slot>,
    } = 9,
    MoveSlotScope {
        row: EntityRef<Slot>,
        scope: u64,
    } = 10,
    InsertBadge {
        holder: i64,
        code: i64,
        label: BoundedString<32>,
    } = 11,
    SetBadgeHolder {
        row: EntityRef<Badge>,
        value: i64,
    } = 12,
    SetBadgeCode {
        row: EntityRef<Badge>,
        value: i64,
    } = 13,
    SetBadgeLabel {
        row: EntityRef<Badge>,
        value: BoundedString<32>,
    } = 14,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.slate_out",version=1,life=owner)]
pub struct SlateOut {
    pub slots: worth_query_decl::BoundedVec<EntityRef<Slot>, 4096>,
    pub badges: worth_query_decl::BoundedVec<EntityRef<Badge>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "slate.edit", writes(Slot, Badge))]
pub struct EditSlate {
    pub ops: worth_query_decl::BoundedVec<SlateOp, 4096>,
}

impl<P> InstalledAction<P> for EditSlate
where
    P: ProgramScope + Declares<Entity, Slot> + Declares<Entity, Badge>,
{
    type Made = SlateOut;
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, P, Self>,
        input: Self,
        _: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = SlateOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                SlateOp::InsertSlot {
                    a,
                    b,
                    start,
                    end,
                    title,
                    body,
                } => out.slots.try_push(w.insert(Slot {
                    a,
                    b,
                    start,
                    end,
                    title,
                    body,
                })?)?,
                SlateOp::InsertSlotInScope {
                    scope,
                    a,
                    b,
                    start,
                    end,
                    title,
                    body,
                } => {
                    out.slots
                        .try_push(w.in_scope(ScopeKey::__from_raw_storage(scope)).insert(
                            Slot {
                                a,
                                b,
                                start,
                                end,
                                title,
                                body,
                            },
                        )?)?
                }
                SlateOp::SetSlotA { row, value } => w.set(row, Slot::A, value)?,
                SlateOp::SetSlotB { row, value } => w.set(row, Slot::B, value)?,
                SlateOp::SetSlotStart { row, value } => w.set(row, Slot::START, value)?,
                SlateOp::SetSlotEnd { row, value } => w.set(row, Slot::END, value)?,
                SlateOp::SetSlotTitle { row, value } => w.set(row, Slot::TITLE, value)?,
                SlateOp::SetSlotBody { row, value } => w.set(row, Slot::BODY, value)?,
                SlateOp::DeleteSlot { row } => w.delete(row)?,
                SlateOp::MoveSlotScope { row, scope } => {
                    w.move_scope(row, ScopeKey::__from_raw_storage(scope))?;
                }
                SlateOp::InsertBadge {
                    holder,
                    code,
                    label,
                } => out.badges.try_push(w.insert(Badge {
                    holder,
                    code,
                    label,
                    share: 0,
                })?)?,
                SlateOp::SetBadgeHolder { row, value } => w.set(row, Badge::HOLDER, value)?,
                SlateOp::SetBadgeCode { row, value } => w.set(row, Badge::CODE, value)?,
                SlateOp::SetBadgeLabel { row, value } => w.set(row, Badge::LABEL, value)?,
            }
        }
        Ok(out)
    }
}

pub fn insert_slot_op(row: Slot) -> SlateOp {
    SlateOp::InsertSlot {
        a: row.a,
        b: row.b,
        start: row.start,
        end: row.end,
        title: row.title,
        body: row.body,
    }
}

pub fn insert_slot_in_scope_op(scope: ScopeKey, row: Slot) -> SlateOp {
    SlateOp::InsertSlotInScope {
        scope: scope.get(),
        a: row.a,
        b: row.b,
        start: row.start,
        end: row.end,
        title: row.title,
        body: row.body,
    }
}

worth_program! {
    pub struct Slate;
    name: "slate.core",


    declare: [Spans, Texts, Slot, Badge, EditSlate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A home and a session that may edit, read sensitive fields and merge.
pub fn slate() -> (Home<Slate>, Session<Slate>) {
    slate_on(&RamDisk::new(), "merger")
}

/// [`slate`] opened on `disk`, its session for a principal named `who`.
pub fn slate_on(disk: &RamDisk, who: &str) -> (Home<Slate>, Session<Slate>) {
    let config = HomeConfig::new(HOME, clock(), worth_query_open::CursorKey::new([7; 32]))
        .birth_key(crate::suite::fixture::paired_key());
    let (home, _) = worth_query_open::HomeBuilder::<Slate>::new(RamMedia::new(disk), config)
        .open()
        .unwrap();
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let session = home.session(principal(&home, who, &rights)).unwrap();
    (home, session)
}

pub fn slot(start: i64, end: i64, title: &str, body: &str) -> Slot {
    Slot {
        a: None,
        b: None,
        start,
        end,
        title: text(title),
        body: text(body),
    }
}

/// A slot keyed `(a, b)`.
pub fn keyed(a: i64, b: i64, title: &str) -> Slot {
    Slot {
        a: Some(a),
        b: Some(b),
        ..slot(0, 1, title, "keyed")
    }
}

/// Runs `ops` as one committed action of `session`; answers its commit.
pub fn edit(session: &Session<Slate>, ops: Vec<SlateOp>) -> Result<(SlateOut, CommitId), Error> {
    let (answer, committed) = session
        .observe_publication(|session| {
            session.act(EditSlate {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))?;
    Ok((answer, committed.commit().unwrap()))
}

pub fn insert(session: &Session<Slate>, row: Slot) -> EntityRef<Slot> {
    edit(session, vec![insert_slot_op(row)]).unwrap().0.slots[0]
}

/// Forks `feature` off the session's branch; the session stays put.
pub fn fork(session: &Session<Slate>) -> BranchId {
    session.branches().create("feature").unwrap()
}

/// Runs `then` on `branch`, then returns the session to `MAIN`.
pub fn on<R>(session: &Session<Slate>, branch: BranchId, then: impl FnOnce() -> R) -> R {
    session.branches().switch(branch).unwrap();
    let answer = then();
    session.branches().switch(MAIN).unwrap();
    answer
}

/// Previews merging `source` into the session's branch, then merges it
/// as previewed: the preview's conflicts and the merge's outcome.
pub fn merge(session: &Session<Slate>, source: BranchId) -> (Vec<Conflict>, Result<(), Error>) {
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let conflicts = review.conflicts().to_vec();
    let merged = session
        .branches()
        .merge_branch(source, Some(review.digest().unwrap()), None)
        .map(drop);
    (conflicts, merged)
}

/// Whether `refused` is the uniqueness law's refusal.
pub fn is_unique_refusal(refused: &Error) -> bool {
    matches!(worth_query_runtime::error_inner(refused), worth_query_runtime::ErrorInner::Relational(inner)
        if matches!(&**inner, worth_relational::Error::Law { law: GraphBreach::Uniqueness, .. }))
}

/// The slots whose interval holds `point`.
pub fn stabbed(session: &Session<Slate>, point: i64) -> Vec<EntityId> {
    let found = session.pin().unwrap();
    let found = found.probe::<Spans>(point).unwrap();
    let mut ids: Vec<_> = found.iter().map(|row| row.entity()).collect();
    ids.sort();
    ids
}

/// The slots whose joined title and body hold `term`.
pub fn found(session: &Session<Slate>, term: &str) -> Vec<EntityId> {
    let hits = session.pin().unwrap().search::<Texts>(&[term], 10).unwrap();
    let mut ids: Vec<_> = hits.iter().map(|hit| hit.row().entity()).collect();
    ids.sort();
    ids
}

#[test]
fn a_scope_move_transfers_composite_claims_and_indexes_at_both_cluster_distances() {
    use super::fixture::{entrant, grant, VIEWER};
    use worth_query_decl::ScopeKey;
    use worth_query_host::GrantTarget;
    for scope in [
        ScopeKey::__from_raw_storage(3),
        ScopeKey::__from_raw_storage(u64::MAX - 64),
    ] {
        let (home, editor) = slate();
        let target = GrantTarget::Scope(scope);
        let who = entrant(&home, "destination");
        grant(&home, ("read", who), VIEWER, target);
        grant(&home, ("write", editor.principal()), EDITOR, target);
        let reader = home.session(who).unwrap();
        let row = insert(&editor, keyed(1, 2, "parcel"));
        let other = edit(
            &editor,
            vec![insert_slot_in_scope_op(scope, keyed(1, 2, "existing"))],
        )
        .unwrap()
        .0
        .slots[0];
        let refused = edit(
            &editor,
            vec![SlateOp::MoveSlotScope {
                row,
                scope: scope.get(),
            }],
        )
        .unwrap_err();
        assert!(is_unique_refusal(&refused), "{refused:?}");
        assert!(found(&reader, "parcel").is_empty());
        assert_eq!(stabbed(&reader, 0), [other.id()]);
        edit(&editor, vec![SlateOp::DeleteSlot { row: other }]).unwrap();
        let branch = fork(&editor);
        on(&editor, branch, || {
            edit(
                &editor,
                vec![SlateOp::MoveSlotScope {
                    row,
                    scope: scope.get(),
                }],
            )
            .unwrap();
        });
        insert(&editor, keyed(8, 9, "other"));
        let (conflicts, merged) = merge(&editor, branch);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        merged.unwrap();
        assert_eq!(found(&reader, "parcel"), [row.id()]);
        assert_eq!(stabbed(&reader, 0), [row.id()]);
        insert(&editor, keyed(1, 2, "released"));
        let duplicate = edit(
            &editor,
            vec![insert_slot_in_scope_op(scope, keyed(1, 2, "duplicate"))],
        )
        .unwrap_err();
        assert!(is_unique_refusal(&duplicate));
    }
}
