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

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, IndexProbe,
    RebacPolicy, Value, WorthAction, WorthEntity, WorthMultikeyIndex,
};
use worth_query_host::{
    Acted, BranchId, CommitId, Conflict, Error, Home, Run, Session, SnapshotRead, MAIN,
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

#[derive(worth_query_decl::WorthManagedIndex)]
#[worth(name = "slate.spans", on = Slot, interval(start, end))]
pub struct Spans;

#[derive(WorthMultikeyIndex)]
#[worth(name = "slate.texts", on = Slot, bm25(title, body))]
pub struct Texts;

#[derive(WorthAction)]
#[worth(name = "slate.edit", writes(Slot, Badge))]
pub struct EditSlate {}

worth_program! {
    pub struct Slate;
    name: "slate.core",
    entities: [Slot, Badge],
    indexes: [Spans, Texts],
    actions: [EditSlate],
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

/// Runs `edit` as one committed action of `session`; answers its commit.
pub fn edit<R>(
    session: &Session<Slate>,
    edit: impl Fn(&mut worth_query_host::Draft<'_, Slate, EditSlate>) -> Result<R, Error>,
) -> Result<(R, CommitId), Error> {
    let (answer, committed) = session
        .act(Run::fresh(session.principal(), EditSlate {}), |draft, _| {
            edit(draft)
        })
        .and_then(Acted::executed)?;
    Ok((answer, committed.commit().unwrap()))
}

pub fn insert(session: &Session<Slate>, row: Slot) -> EntityRef<Slot> {
    let row = std::cell::RefCell::new(Some(row));
    edit(session, |w| w.insert(row.borrow_mut().take().unwrap()))
        .unwrap()
        .0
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
    let found = found
        .probe::<Spans>(&IndexProbe::Stab(Value::Int(point)))
        .unwrap();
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
        let (other, _) = edit(&editor, |w| {
            w.in_scope(scope).insert(keyed(1, 2, "existing"))
        })
        .unwrap();
        let refused = edit(&editor, |w| w.move_scope(row, scope)).unwrap_err();
        assert!(is_unique_refusal(&refused), "{refused:?}");
        assert!(found(&reader, "parcel").is_empty());
        assert_eq!(stabbed(&reader, 0), [other.id()]);
        edit(&editor, |w| w.delete(other)).unwrap();
        let branch = fork(&editor);
        on(&editor, branch, || {
            edit(&editor, |w| w.move_scope(row, scope)).unwrap();
        });
        insert(&editor, keyed(8, 9, "other"));
        let (conflicts, merged) = merge(&editor, branch);
        assert!(conflicts.is_empty(), "{conflicts:?}");
        merged.unwrap();
        assert_eq!(found(&reader, "parcel"), [row.id()]);
        assert_eq!(stabbed(&reader, 0), [row.id()]);
        insert(&editor, keyed(1, 2, "released"));
        let duplicate = edit(&editor, |w| {
            w.in_scope(scope).insert(keyed(1, 2, "duplicate"))
        })
        .unwrap_err();
        assert!(is_unique_refusal(&duplicate));
    }
}
