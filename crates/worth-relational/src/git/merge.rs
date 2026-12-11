//! The structural three-way merge of branch rows. Keys are aspect-granular
//! and every declared field is its own aspect, so edits of different
//! fields of one entity never meet, and resolving one field's conflict
//! never touches a sibling. A key both sides changed differently merges by
//! its aspect's declared law through worth-merge's verified kernels
//! (counter, last-writer-wins, additive set, prefer-richer); lineage
//! records follow structural naming precedence; everything else is a
//! conflict unless a plan resolves it.
//!
//! A side whose atom for a key keeps the base's stamp has not changed it:
//! the Lamport merge clock makes every commit's clock exceed every
//! ancestor's, so along one history a rewrite always moves the stamp; a
//! stamp match is an O(1) skip, and only otherwise are cells compared. A
//! replayed commit's base is no ancestor of the target, so a replay skips
//! by stamp on the source side alone. The
//! target and the source are not one history (two concurrent commits can
//! share a stamp over different cells), so they are compared by value. A
//! merge leaves the target's atom unwritten only when that keeps the law
//! (`lamport_sound` in `proofs/lean/relational/FieldMergeClock.lean`):
//! the target and source hold one atom, or the source still holds every
//! base's stamp. Any other outcome equal to the target's cell is written
//! again at the merge clock, so no merge commit holds a stamp an ancestor
//! holds over another cell.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::AbilityId;
use worth_id::{CommitId, EntityId, HomeId, SchemaAspectId};
use worth_merge::{check_all_bases_agree, FieldOutcome, MergePlan, SignedDelta};
use worth_value::encode_column;

use super::laws::{by_law, count, Resolution, Sides};
use super::manual::{manual_escalation, ManualMerge};
use crate::naming::{is_lineage_row, resolve_lineage, NameResolution};
use crate::rows::{Atom, Cell, RowKey, RowSpace, Scope, RESERVED_CLUSTERS};
use crate::schema::Schema;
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

    /// Resolves the conflict on `aspect` of `entity` (one declared field of
    /// an application entity) by `side`, wherever the entity is placed;
    /// the same choice as [`Resolutions::choose`] on its conflict.
    pub fn choose_aspect(
        &mut self,
        entity: EntityId,
        aspect: SchemaAspectId,
        side: Side,
    ) -> &mut Self {
        self.0.insert(aspect_subject(entity, aspect), side);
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

/// The plan subject of `key`: an application aspect is named by its entity
/// and aspect alone, so a resolution never depends on where the entity is
/// placed; every other row by its whole key.
pub(crate) fn subject(key: &RowKey) -> Vec<u8> {
    match key.bundled() {
        true => aspect_subject(key.entity(), key.aspect()),
        false => encoded(key),
    }
}

fn aspect_subject(entity: EntityId, aspect: SchemaAspectId) -> Vec<u8> {
    encoded(&RowKey::new(Scope::Branch, 0, entity, aspect))
}

fn encoded(key: &RowKey) -> Vec<u8> {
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
    /// How manual fields merge: escalated only by a branch merge.
    pub(crate) manual: ManualMerge<'a>,
    /// Whether the target descends from every base (a branch merge or an
    /// adoption); a replayed commit's base is no ancestor of the target.
    pub(crate) target_descends: bool,
}

/// Whether `side` kept `base`'s version of a key: when they are one history
/// (`lineage`), one stamp is one write and decides in O(1); otherwise, or
/// on differing stamps, the cells decide.
fn kept(base: &Option<Atom>, side: &Option<Atom>, lineage: bool) -> bool {
    match (base, side) {
        (Some(base), Some(side)) => {
            (lineage && base.stamp() == side.stamp()) || base.cell() == side.cell()
        }
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

/// Whether the merge may leave the target's atom unwritten: the two sides
/// hold one atom, or the source still holds every base's stamped atom
/// (`FieldMerge.keepTarget`). A base and a source that both lack the key
/// witness nothing: the source may have written and removed it since, at
/// a stamp the target's atom shares, so only a held stamp counts.
fn keeps_target(bases: &[Option<Atom>], target: &Option<Atom>, source: &Option<Atom>) -> bool {
    let same = match (target, source) {
        (Some(target), Some(source)) => target.same(source),
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    };
    same || bases.iter().all(|base| match (base, source) {
        (Some(base), Some(source)) => base.stamp() == source.stamp(),
        (None, None) | (Some(_), None) | (None, Some(_)) => false,
    })
}

fn cell_of(side: &Option<Atom>) -> Option<Cell> {
    side.as_ref().map(|atom| atom.cell().clone())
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
        let read = |rows: &RowSpace| rows.get(key);
        let (target, source) = (read(sides.target)?, read(sides.source)?);
        let bases = (sides.bases.iter())
            .map(read)
            .collect::<Result<Vec<_>, _>>()?;
        let keep = |outcome: &mut MergeOutcome| {
            if let Some(cell) = cell_of(&target).filter(|_| !keeps_target(&bases, &target, &source))
            {
                outcome.writes.push((*key, Some(cell)));
            }
        };
        if cell_of(&target) == cell_of(&source) {
            keep(&mut outcome);
            continue;
        }
        if sides.manual.escalates() {
            let cells: Vec<_> = bases.iter().map(cell_of).collect();
            let three = (&cells[..], &cell_of(&target), &cell_of(&source));
            if let Some(abilities) = manual_escalation(schema, key, sides.manual, three) {
                match resolutions.choice(key) {
                    Some(side) => {
                        let resolved = abilities.into_iter().map(|ability| (*key, ability));
                        outcome.resolved.extend(resolved);
                        match side {
                            Side::Source => outcome.writes.push((*key, cell_of(&source))),
                            Side::Target => keep(&mut outcome),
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
        let mut decided = Vec::with_capacity(bases.len());
        for base in &bases {
            let lineage = sides.target_descends;
            decided.push(decide(
                schema,
                key,
                (base, &target, &source),
                (resolutions, lineage),
            )?);
        }
        let source = cell_of(&source);
        let outcomes: Vec<FieldOutcome> = decided
            .iter()
            .map(|decision| field_outcome(decision, &source))
            .collect();
        // A law may write a value neither side holds (a counter's sum, a
        // set's union) that differs by base under one normalized outcome,
        // so the bases must then agree on the written row itself.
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
            Ok(None) => keep(&mut outcome),
            Err(kind) => outcome.conflicts.push(MergeConflict { key: *key, kind }),
        }
    }
    Ok(outcome)
}

/// One key against one base: unchanged on the source keeps the target's,
/// unchanged on the target takes the source's, and both changed is the
/// caller's choice, the aspect's law, or a conflict.
fn decide(
    schema: &Schema,
    key: &RowKey,
    sides: Sides<'_>,
    (resolutions, target_lineage): (&Resolutions, bool),
) -> Result<Resolution, Error> {
    let (base, target, source) = sides;
    // The source is always one history with the base: a merge's or an
    // adoption's descends from it, a pick's commit is its child, and a
    // revert's parent is its parent.
    if kept(base, source, true) {
        return Ok(Ok(None));
    }
    if kept(base, target, target_lineage) {
        return Ok(Ok(Some(cell_of(source))));
    }
    Ok(match resolutions.choice(key) {
        Some(Side::Target) => Ok(None),
        Some(Side::Source) => Ok(Some(cell_of(source))),
        None => auto_resolve(schema, key, sides)?,
    })
}

/// A decision as worth-merge's normalized outcome, which is what bases must
/// agree on.
fn field_outcome(decision: &Resolution, source: &Option<Cell>) -> FieldOutcome {
    match decision {
        Ok(None) => FieldOutcome::Target,
        Ok(Some(written)) if written == source => FieldOutcome::Source,
        Ok(Some(written)) => match count(written.as_ref()) {
            Some(value) => FieldOutcome::Count(SignedDelta::from_i64(value)),
            None => FieldOutcome::BothModified,
        },
        Err(ConflictKind::CounterOutOfRange) => FieldOutcome::CounterOutOfRange,
        Err(_) => FieldOutcome::BothModified,
    }
}

fn auto_resolve(schema: &Schema, key: &RowKey, sides: Sides<'_>) -> Result<Resolution, Error> {
    let (base, target, source) = sides;
    if is_lineage_row(key) {
        let (base, target, source) = (cell_of(base), cell_of(target), cell_of(source));
        return Ok(
            match resolve_lineage(base.as_ref(), target.as_ref(), source.as_ref())? {
                NameResolution::Target => Ok(None),
                NameResolution::Source => Ok(Some(source)),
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
        return Ok(by_law(decl.merge(), sides));
    }
    Ok(Err(ConflictKind::BothModified))
}
