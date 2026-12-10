//! The structural three-way merge of branch rows. Keys are aspect-granular,
//! so edits of different aspects of one entity never meet, and a fields
//! aspect both sides changed merges field by field, so edits of different
//! fields of one row never meet either; counters merge
//! both sides' deltas through worth-merge's verified counter rule; lineage
//! records follow structural naming precedence; everything else that both
//! sides changed differently is a conflict unless a plan resolves it.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::AbilityId;
use worth_id::{CommitId, EntityId, HomeId, SchemaAspectId};
use worth_merge::{
    check_all_bases_agree, reconcile_counter, CounterEvent, FieldOutcome, MergePlan, SignedDelta,
};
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
    /// The source changed a manual field: only an explicit resolution
    /// merges it.
    Manual,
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

/// The plan subject naming the home a plan was made in: plain text, where
/// every row subject is an encoded row key led by its codec's wire tag.
const PLAN_HOME: &[u8] = b"worth.relational.merge_plan.home";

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

    /// These resolutions, with `more`'s for every conflict these leave
    /// unresolved.
    #[must_use]
    pub fn merged_with(mut self, more: &Self) -> Self {
        for (subject, side) in &more.0 {
            self.0.entry(subject.clone()).or_insert(*side);
        }
        self
    }

    /// The worth-merge plan these resolutions make for one merge in
    /// `home`. The plan names the home it was made in under a subject no
    /// row's can be, so a plan sealed in one home (an environment fork of
    /// another included) is never one another home honors.
    pub(crate) fn plan(
        &self,
        home: HomeId,
        target: CommitId,
        source: CommitId,
        bases: &[CommitId],
    ) -> Result<MergePlan, Error> {
        let mut plan = MergePlan::new(target, source, bases);
        plan.resolve(PLAN_HOME, &home.to_bytes())?;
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
    /// Every escalated manual row the resolutions resolved whose field
    /// names an ability its resolution needs.
    pub(crate) resolved: Vec<(RowKey, AbilityId)>,
}

/// The sides of a merge: every maximal common ancestor (one, unless the
/// history criss-crosses), the target and the source.
pub(crate) struct MergeSides<'a> {
    pub(crate) bases: &'a [RowSpace],
    pub(crate) target: &'a RowSpace,
    pub(crate) source: &'a RowSpace,
    /// Whether manual fields escalate: a merge or replay of another
    /// branch's change, never the adoption of a branch's own gesture.
    pub(crate) manual: bool,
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
        if sides.manual {
            let mut escalated = None;
            for base in sides.bases {
                let base = read(base)?;
                escalated = escalated.or(manual_escalation(schema, key, (&base, &target, &source)));
            }
            if let Some(field) = escalated {
                match resolutions.choice(key) {
                    Some(side) => {
                        outcome
                            .resolved
                            .extend(field.map(|ability| (*key, ability)));
                        if side == Side::Source {
                            outcome.writes.push((*key, source));
                        }
                    }
                    None => outcome.conflicts.push(MergeConflict {
                        key: *key,
                        kind: ConflictKind::Manual,
                    }),
                }
                continue;
            }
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
        // A field-wise merge may differ by base under one normalized
        // outcome, so the bases must then agree on the written row itself.
        let same = decided.iter().all(Result::is_err)
            || decided
                .windows(2)
                .all(|pair| matches!(pair, [first, second] if first == second));
        let resolved = if check_all_bases_agree(&outcomes) && same {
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
    Ok(outcome)
}

/// Whether the source's change of `key` against one base escalates a
/// manual field of its aspect, and the ability resolving it needs.
fn manual_escalation(
    schema: &Schema,
    key: &RowKey,
    (base, target, source): (&Option<Cell>, &Option<Cell>, &Option<Cell>),
) -> Option<Option<AbilityId>> {
    if key.scope() != Scope::Branch || key.cluster() >= RESERVED_CLUSTERS {
        return None;
    }
    let decl = schema.aspect(key.aspect()).ok()?;
    let cells = (base.as_deref(), target.as_deref(), source.as_deref());
    decl.escalated(cells)
        .map(|field| field.resolution_ability())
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
    if target.is_none() || source.is_none() {
        return Ok(Err(ConflictKind::ModifyDelete));
    }
    if key.scope() == Scope::Branch
        && key.cluster() < RESERVED_CLUSTERS
        && let Ok(decl) = schema.aspect(key.aspect())
    {
        return Ok(match decl.merge() {
            AspectMerge::Counter { minimum, maximum } => {
                merge_counter((base, target, source), minimum, maximum)
            }
            AspectMerge::Fields => merge_fields((base, target, source)),
        });
    }
    Ok(Err(ConflictKind::BothModified))
}

/// Field by field against the base: equal edits agree, a one-sided edit
/// wins, and only a field both sides changed differently conflicts.
fn merge_fields(sides: (&Option<Cell>, &Option<Cell>, &Option<Cell>)) -> Resolution {
    let (Some(base), Some(target), Some(source)) = sides else {
        return Err(ConflictKind::BothModified);
    };
    if base.len() != target.len() || base.len() != source.len() {
        return Err(ConflictKind::BothModified);
    }
    let mut merged = Vec::with_capacity(base.len());
    for ((base, target), source) in base.iter().zip(target.iter()).zip(source.iter()) {
        merged.push(match () {
            () if base == source || target == source => target.clone(),
            () if base == target => source.clone(),
            () => return Err(ConflictKind::BothModified),
        });
    }
    let merged = cell(merged);
    Ok(match merged == *target {
        true => None,
        false => Some(Some(merged)),
    })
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
