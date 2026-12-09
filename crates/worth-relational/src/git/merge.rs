//! The structural three-way merge of branch rows. Keys are aspect-granular,
//! so edits of different aspects of one entity never meet; counters merge
//! both sides' deltas through worth-merge's verified counter rule; lineage
//! records follow structural naming precedence; everything else that both
//! sides changed differently is a conflict unless a plan resolves it.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_merge::{
    check_all_bases_agree, reconcile_counter, CounterEvent, FieldOutcome, MergePlan, SignedDelta,
};
use worth_value::{encode_column, Value};

use crate::naming::{is_lineage_row, resolve_lineage, NameResolution};
use crate::rows::{cell, Cell, RowKey, RowSpace, Scope, SystemCluster, RESERVED_CLUSTERS};
use crate::schema::{AspectMerge, Schema};
use crate::Error;

/// Why one key could not merge on its own.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConflictKind {
    /// Both sides changed the row to different values.
    BothModified,
    /// One side changed the row, the other deleted it.
    ModifyDelete,
    /// The counter's merged value leaves its declared range.
    CounterOutOfRange,
    /// Two incompatible lineage changes of one persistent name.
    Naming,
    /// Both sides birthed one persistent name on different holders.
    OccurrenceCollision,
    /// Two live names claim one holder; resolving by side keeps the name
    /// that side gave it and retires the other.
    HolderCollision,
    /// The merged rows break a graph law or row rule.
    Law,
    /// The merge bases disagree on the row's outcome (a criss-cross
    /// history), so no single base decides it.
    BasesDisagree,
}

/// One unresolved merge conflict.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MergeConflict {
    pub(crate) key: RowKey,
    pub(crate) kind: ConflictKind,
}

impl MergeConflict {
    pub fn entity(&self) -> EntityId {
        self.key.entity()
    }

    pub fn aspect(&self) -> SchemaAspectId {
        self.key.aspect()
    }

    pub fn kind(&self) -> ConflictKind {
        self.kind
    }

    /// The subject a merge plan resolves this conflict by.
    pub fn subject(&self) -> Vec<u8> {
        subject(&self.key)
    }
}

/// Which side's row a resolved conflict keeps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    Target,
    Source,
}

/// A caller's resolutions of previewed conflicts. Its [`MergePlan`] digest
/// names the merge it describes.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Resolutions(BTreeMap<Vec<u8>, Side>);

impl Resolutions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn choose(&mut self, conflict: &MergeConflict, side: Side) -> &mut Self {
        self.0.insert(conflict.subject(), side);
        self
    }

    /// The worth-merge plan these resolutions make for one merge.
    pub(crate) fn plan(
        &self,
        target: CommitId,
        source: CommitId,
        bases: &[CommitId],
    ) -> Result<MergePlan, Error> {
        let mut plan = MergePlan::new(target, source, bases);
        for (subject, side) in &self.0 {
            plan.resolve(
                subject,
                match side {
                    Side::Target => b"target",
                    Side::Source => b"source",
                },
            )?;
        }
        Ok(plan)
    }

    pub(crate) fn choice(&self, key: &RowKey) -> Option<Side> {
        self.0.get(&subject(key)).copied()
    }
}

pub(crate) fn subject(key: &RowKey) -> Vec<u8> {
    encode_column(key)
        .map(|bytes| bytes.into_vec())
        .unwrap_or_default()
}

/// The rows a merge writes onto the target, and what it could not decide.
#[derive(Default)]
pub(crate) struct MergeOutcome {
    pub(crate) writes: Vec<(RowKey, Option<Cell>)>,
    pub(crate) conflicts: Vec<MergeConflict>,
}

/// The sides of a merge: every maximal common ancestor (one, unless the
/// history criss-crosses), the target and the source.
pub(crate) struct MergeSides<'a> {
    pub(crate) bases: &'a [RowSpace],
    pub(crate) target: &'a RowSpace,
    pub(crate) source: &'a RowSpace,
}

/// Merges `keys` (every key either side changed since a base). Each key is
/// decided against every base; when the bases disagree on its outcome
/// (worth-merge's verified [`check_all_bases_agree`]) it is a conflict, so
/// a criss-cross never lets one arbitrary base revert the other's work.
pub(crate) fn merge_rows(
    schema: &Schema,
    sides: &MergeSides<'_>,
    keys: &BTreeSet<RowKey>,
    resolutions: &Resolutions,
) -> Result<MergeOutcome, Error> {
    let mut outcome = MergeOutcome::default();
    for key in keys {
        let read = |rows: &RowSpace| -> Result<_, Error> {
            Ok(rows.get(key)?.map(|row| row.cell().clone()))
        };
        let (target, source) = (read(sides.target)?, read(sides.source)?);
        if target == source {
            continue;
        }
        let mut decided = Vec::with_capacity(sides.bases.len());
        for base in sides.bases {
            let base = read(base)?;
            decided.push(decide(schema, key, (&base, &target, &source), resolutions)?);
        }
        let outcomes: Vec<FieldOutcome> = decided
            .iter()
            .map(|decision| field_outcome(decision, &source))
            .collect();
        let resolved = if check_all_bases_agree(&outcomes) {
            decided.swap_remove(0)
        } else {
            match resolutions.choice(key) {
                Some(Side::Target) => Ok(None),
                Some(Side::Source) => Ok(Some(source)),
                None => Err(ConflictKind::BasesDisagree),
            }
        };
        match resolved {
            Ok(Some(written)) => outcome.writes.push((*key, written)),
            Ok(None) => {}
            Err(kind) => outcome.conflicts.push(MergeConflict { key: *key, kind }),
        }
    }
    orphans(sides, keys, resolutions, &mut outcome)?;
    Ok(outcome)
}

/// An entity the merge leaves without a directory row keeps no other row:
/// one side deleting the entity while the other adds or rewrites one of its
/// rows is a [`ConflictKind::ModifyDelete`] on that row. Only the deleting
/// side's absence resolves it; keeping the row would need the entity back,
/// which a merge never invents.
fn orphans(
    sides: &MergeSides<'_>,
    keys: &BTreeSet<RowKey>,
    resolutions: &Resolutions,
    outcome: &mut MergeOutcome,
) -> Result<(), Error> {
    let written: BTreeMap<RowKey, bool> = outcome
        .writes
        .iter()
        .map(|(key, row)| (*key, row.is_some()))
        .collect();
    let merged = |key: &RowKey| -> Result<bool, Error> {
        match written.get(key) {
            Some(present) => Ok(*present),
            None => Ok(sides.target.get(key)?.is_some()),
        }
    };
    let mut dead = BTreeSet::new();
    for key in keys.iter().filter(|key| is_directory(key)) {
        if !merged(key)? {
            dead.insert(key.entity());
        }
    }
    let mut orphaned = Vec::new();
    for key in keys {
        let owned = key.scope() == Scope::Branch && !is_directory(key);
        if owned && dead.contains(&key.entity()) && merged(key)? {
            orphaned.push(*key);
        }
    }
    for key in orphaned {
        outcome.writes.retain(|(written, _)| *written != key);
        if outcome.conflicts.iter().any(|conflict| conflict.key == key) {
            continue;
        }
        let absent = match resolutions.choice(&key) {
            Some(Side::Target) => sides.target.get(&key)?.is_none(),
            Some(Side::Source) => sides.source.get(&key)?.is_none(),
            None => false,
        };
        match (absent, sides.target.get(&key)?.is_some()) {
            (true, true) => outcome.writes.push((key, None)),
            (true, false) => {}
            (false, _) => outcome.conflicts.push(MergeConflict {
                key,
                kind: ConflictKind::ModifyDelete,
            }),
        }
    }
    Ok(())
}

fn is_directory(key: &RowKey) -> bool {
    key.scope() == Scope::Branch && key.cluster() == SystemCluster::Directory.id()
}

/// One key against one base: unchanged on the source keeps the target's,
/// unchanged on the target takes the source's, and both changed is the
/// caller's choice, an automatic rule, or a conflict.
fn decide(
    schema: &Schema,
    key: &RowKey,
    sides: (&Option<Cell>, &Option<Cell>, &Option<Cell>),
    resolutions: &Resolutions,
) -> Result<Resolution, Error> {
    let (base, target, source) = sides;
    if base == source {
        return Ok(Ok(None));
    }
    if base == target {
        return Ok(Ok(Some(source.clone())));
    }
    Ok(match resolutions.choice(key) {
        Some(Side::Target) => Ok(None),
        Some(Side::Source) => Ok(Some(source.clone())),
        None => auto_resolve(schema, key, sides)?,
    })
}

/// A decision as worth-merge's normalized outcome, which is what bases must
/// agree on.
fn field_outcome(decision: &Resolution, source: &Option<Cell>) -> FieldOutcome {
    match decision {
        Ok(None) => FieldOutcome::Target,
        Ok(Some(written)) if written == source => FieldOutcome::Source,
        Ok(Some(written)) => match count(written) {
            Some(value) => FieldOutcome::Count(SignedDelta::from_i64(value)),
            None => FieldOutcome::BothModified,
        },
        Err(ConflictKind::CounterOutOfRange) => FieldOutcome::CounterOutOfRange,
        Err(_) => FieldOutcome::BothModified,
    }
}

/// A key both sides changed differently: `Ok(Some(row))` writes the row,
/// `Ok(None)` keeps the target's, `Err` is a conflict.
type Resolution = Result<Option<Option<Cell>>, ConflictKind>;

fn auto_resolve(
    schema: &Schema,
    key: &RowKey,
    sides: (&Option<Cell>, &Option<Cell>, &Option<Cell>),
) -> Result<Resolution, Error> {
    let (base, target, source) = sides;
    if is_lineage_row(key) {
        return Ok(
            match resolve_lineage(base.as_ref(), target.as_ref(), source.as_ref())? {
                NameResolution::Target => Ok(None),
                NameResolution::Source => Ok(Some(source.clone())),
                NameResolution::Conflict => Err(ConflictKind::Naming),
                NameResolution::OccurrenceCollision => Err(ConflictKind::OccurrenceCollision),
            },
        );
    }
    if key.scope() == Scope::Branch
        && key.cluster() < RESERVED_CLUSTERS
        && let Ok(decl) = schema.aspect(key.aspect())
        && let AspectMerge::Counter { minimum, maximum } = decl.merge()
    {
        return Ok(merge_counter((base, target, source), minimum, maximum));
    }
    Ok(Err(if target.is_none() || source.is_none() {
        ConflictKind::ModifyDelete
    } else {
        ConflictKind::BothModified
    }))
}

fn count(cell: &Option<Cell>) -> Option<i64> {
    match cell.as_deref() {
        Some([Value::Int(count)]) => Some(*count),
        _ => None,
    }
}

/// Both sides' deltas since the base, added by the verified counter rule.
fn merge_counter(
    sides: (&Option<Cell>, &Option<Cell>, &Option<Cell>),
    minimum: i64,
    maximum: i64,
) -> Resolution {
    let (Some(base), Some(target), Some(source)) = (count(sides.0), count(sides.1), count(sides.2))
    else {
        return Err(ConflictKind::ModifyDelete);
    };
    // Both deltas are exact in i128: two i64 values never differ by more.
    let event = |event, side: i64| CounterEvent {
        event,
        weight: SignedDelta::from_i128(i128::from(side) - i128::from(base)),
    };
    let merged = reconcile_counter(
        SignedDelta::from_i64(base),
        &vec![event(1, target)],
        &vec![event(2, source)],
        SignedDelta::from_i64(minimum),
        SignedDelta::from_i64(maximum),
    )
    .map_err(|_| ConflictKind::CounterOutOfRange)?;
    let merged = merged
        .to_i128()
        .and_then(|value| i64::try_from(value).ok())
        .ok_or(ConflictKind::CounterOutOfRange)?;
    Ok(Some(Some(cell(vec![Value::Int(merged)]))))
}
