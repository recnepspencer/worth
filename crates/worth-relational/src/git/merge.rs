//! The structural three-way merge of branch rows. Keys are aspect-granular,
//! so edits of different aspects of one entity never meet; counters merge
//! both sides' deltas through worth-merge's verified counter rule; lineage
//! records follow structural naming precedence; everything else that both
//! sides changed differently is a conflict unless a plan resolves it.

use std::collections::{BTreeMap, BTreeSet};

use worth_id::{CommitId, EntityId, SchemaAspectId};
use worth_merge::{reconcile_counter, CounterEvent, MergePlan, SignedDelta};
use worth_value::{encode_column, Value};

use crate::naming::{is_lineage_row, resolve_lineage, NameResolution};
use crate::rows::{cell, Cell, RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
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
    /// The merged rows break a graph law or row rule.
    Law,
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

    fn choice(&self, key: &RowKey) -> Option<Side> {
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

/// The three sides of a merge.
pub(crate) struct MergeSides<'a> {
    pub(crate) base: &'a RowSpace,
    pub(crate) target: &'a RowSpace,
    pub(crate) source: &'a RowSpace,
}

/// Merges `keys` (every key either side changed since the base).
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
        let (base, target, source) = (read(sides.base)?, read(sides.target)?, read(sides.source)?);
        if target == source || base == source {
            continue;
        }
        if base == target {
            outcome.writes.push((*key, source));
            continue;
        }
        let resolved = match resolutions.choice(key) {
            Some(Side::Target) => Ok(None),
            Some(Side::Source) => Ok(Some(source)),
            None => auto_resolve(schema, key, (&base, &target, &source))?,
        };
        match resolved {
            Ok(Some(written)) => outcome.writes.push((*key, written)),
            Ok(None) => {}
            Err(kind) => outcome.conflicts.push(MergeConflict { key: *key, kind }),
        }
    }
    Ok(outcome)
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
        return Ok(match resolve_lineage(target.as_ref(), source.as_ref())? {
            NameResolution::Target => Ok(None),
            NameResolution::Source => Ok(Some(source.clone())),
            NameResolution::Conflict => Err(ConflictKind::Naming),
        });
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
