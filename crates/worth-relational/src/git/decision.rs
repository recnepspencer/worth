//! One key's merge result and the reason for it. Publication uses the
//! write and conflict, historical reads use the same decision without
//! supplying resolutions. Neither records the reason on disk.

use worth_merge::{check_all_bases_agree, FieldOutcome};

use super::laws::{agree, aspect_of, by_law, kept, Decision, Resolution, Sides};
use super::manual::manual_escalation;
use super::merge::{ConflictKind, MergeOutcome, MergeSides, Resolutions, Side};
use super::placement::{only_holder_scopes, Placements};
use super::SharedCounters;
use crate::naming::{is_lineage_row, resolve_lineage, NameResolution, Record};
use crate::rows::{aspect_key, directory_key, Atom, RowKey, RowSpace, StoredCell};
use crate::schema::{MergeLaw, Schema};
use crate::Error;

/// How a field was reconciled against the merge bases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeDecision {
    Converged,
    KeptTarget,
    TookSource,
    AutoLaw(MergeLaw),
    ManualResolution,
    LineagePrecedence,
}

pub(crate) struct KeyResult {
    pub(super) key: RowKey,
    pub(super) resolution: Resolution,
    pub(super) reason: Option<MergeDecision>,
}

impl MergeSides<'_> {
    /// Placement checks judge the original bundle. Only a replay whose
    /// source counter kept its base value can follow a target move without
    /// conflicting. Weigh its events and fence the row at the new key.
    fn relocated_counter(
        &self,
        key: &RowKey,
        bases: &[Option<Atom>],
        source: &Option<Atom>,
        shared: &SharedCounters,
    ) -> Result<Option<RowKey>, Error> {
        if !self.target_descends
            && shared.touches(key)
            && let ([Some(base)], Some(after)) = (bases, source)
            && base.cell() == after.cell()
            && let Some(at) = self.target.placement(key.entity())?
            && at.cluster != key.cluster()
        {
            return Ok(Some(aspect_key(at, key.entity(), key.aspect())));
        }
        Ok(None)
    }

    /// Infer the decision observable in the landed snapshot. A conflict
    /// or a result overriding the automatic value required a resolution.
    pub(crate) fn explain(
        &self,
        schema: &Schema,
        key: &RowKey,
        landed: &RowSpace,
        mut shared: SharedCounters,
    ) -> Result<Option<MergeDecision>, Error> {
        let resolutions = Resolutions::new();
        let mut outcome = MergeOutcome::default();
        let moves = if key.bundled() {
            let directory = [directory_key(key.entity())].into();
            Placements::decide(schema, self, &directory, &resolutions, &mut outcome)?
        } else {
            Placements::default()
        };
        let result = self.resolve(schema, key, &moves, &resolutions, &mut outcome, &mut shared)?;
        let key = &result.key;
        let automatic = match result.resolution {
            Ok(Some(write)) => write,
            Ok(None) => cell_of(&self.target.get(key)?),
            Err(_) => return Ok(Some(MergeDecision::ManualResolution)),
        };
        if automatic != cell_of(&landed.get(key)?) {
            return Ok(Some(MergeDecision::ManualResolution));
        }
        Ok(result.reason)
    }

    pub(super) fn resolve(
        &self,
        schema: &Schema,
        key: &RowKey,
        moves: &Placements,
        resolutions: &Resolutions,
        outcome: &mut MergeOutcome,
        shared: &mut SharedCounters,
    ) -> Result<KeyResult, Error> {
        let source = self.source.get(key)?;
        let bases = self
            .bases
            .iter()
            .map(|base| moves.base(base, key))
            .collect::<Result<Vec<_>, _>>()?;
        let moved = self.relocated_counter(key, &bases, &source, shared)?;
        outcome.relocated_reads.extend(moved);
        let key = moved.as_ref().unwrap_or(key);
        let target = self.target.get(key)?;
        // A single-parent directory move refreshes the receiving holder's
        // scopes at seal. It carries no independent change to the name.
        let scope_move = if self.single_parent
            && is_lineage_row(key)
            && let [base] = bases.as_slice()
        {
            only_holder_scopes(
                base.as_ref().map(Atom::cell),
                source.as_ref().map(Atom::cell),
            )?
        } else {
            false
        };
        if scope_move
            || (target == source
                && bases
                    .iter()
                    .enumerate()
                    .all(|(index, base)| base == &source && shared.weight(key, index) == 0)
                && !shared.touches(key))
        {
            return Ok(KeyResult {
                key: *key,
                resolution: Ok(None),
                reason: None,
            });
        }
        let aspect = aspect_of(schema, key);
        let law = aspect.map(crate::AspectDecl::merge);
        let adopted = self.adopts(&bases, &source);
        let finish = |resolution: Resolution, reason, shared: &SharedCounters| {
            let resolution = match resolution {
                Ok(None)
                    if adopted
                        || shared.touches(key)
                        || !keeps_target(&bases, &target, &source) =>
                {
                    Ok(cell_of(&target).map(Some))
                }
                other => other,
            };
            KeyResult {
                key: *key,
                resolution,
                reason: Some(reason),
            }
        };
        if agree(law, &bases, (&target, &source)) {
            return Ok(finish(Ok(None), MergeDecision::Converged, shared));
        }
        let manual = |kind, choice, shared: &mut SharedCounters| {
            if let Some(side) = choice {
                shared.resolve(key, side);
            }
            let resolution = match choice {
                Some(Side::Target) => Ok(None),
                Some(Side::Source) => Ok(Some(cell_of(&source))),
                None => Err(kind),
            };
            finish(resolution, MergeDecision::ManualResolution, shared)
        };
        if self.manual.escalates() {
            let cells: Vec<_> = bases.iter().map(cell_of).collect();
            let three = (&cells[..], &cell_of(&target), &cell_of(&source));
            if let Some(abilities) = manual_escalation(schema, key, self.manual, three) {
                let choice = moves.choice(key).or_else(|| resolutions.choice(key));
                let chosen = manual(ConflictKind::Manual, choice, shared);
                if chosen.resolution.is_ok() {
                    outcome
                        .resolved
                        .extend(abilities.into_iter().map(|ability| (*key, ability)));
                }
                return Ok(chosen);
            }
        }
        if let Some(side) = moves.choice(key) {
            return Ok(manual(ConflictKind::PlacementConflict, Some(side), shared));
        }
        // A graph repair cannot keep a deleted entity alive. Require a
        // base rank (not a new insertion) and a missing directory entry
        // (not a move or the removal of a field on a live entity).
        if (target.is_none() || source.is_none())
            && bases.iter().any(Option::is_some)
            && schema.is_topological_rank(key)
        {
            if target.is_none() && self.target.placement(key.entity())?.is_none() {
                return Ok(finish(Ok(None), MergeDecision::KeptTarget, shared));
            }
            if source.is_none() && self.source.placement(key.entity())?.is_none() {
                return Ok(finish(Ok(Some(None)), MergeDecision::TookSource, shared));
            }
        }
        // Disputed typed records share one choice for the whole split.
        // Defer it until settle_splits has collected all conflicts.
        let mut choice = resolutions.choice(key);
        if choice.is_some()
            && is_lineage_row(key)
            && let Some(row) = target.as_ref().or(source.as_ref())
            && super::splits::typed(schema, row.cell())?
        {
            choice = None;
        }
        let Some((resolution, reason)) =
            self.agreement((aspect, key), &bases, (&target, &source), choice, shared)?
        else {
            // Two records precedence settles as one, such as a retirement
            // each base landed at its own clock, leave nothing to choose.
            if is_lineage_row(key) {
                let ((settled, _), why) = auto_resolve(aspect, key, (&None, &target, &source))?;
                if settled.is_ok() {
                    return Ok(finish(settled, why, shared));
                }
            }
            return Ok(manual(ConflictKind::BasesDisagree, choice, shared));
        };
        Ok(finish(resolution, reason, shared))
    }

    fn agreement(
        &self,
        (aspect, key): (Option<&crate::AspectDecl>, &RowKey),
        bases: &[Option<Atom>],
        (target, source): (&Option<Atom>, &Option<Atom>),
        choice: Option<Side>,
        shared: &mut SharedCounters,
    ) -> Result<Option<(Resolution, MergeDecision)>, Error> {
        let mut outcomes = Vec::with_capacity(bases.len());
        let mut first = None;
        let mut reason = MergeDecision::Converged;
        for (index, base) in bases.iter().enumerate() {
            let sides = (base, target, source);
            let ((resolution, kernel), why) = decide(
                (aspect, key),
                sides,
                (choice, self.target_descends),
                shared.weight(key, index),
            )?;
            first.get_or_insert((resolution, why));
            outcomes.push(kernel);
            // Equal outcomes can include a one-sided choice against one
            // base and a law against another. Retain the law in either order.
            match why {
                MergeDecision::ManualResolution => reason = why,
                MergeDecision::AutoLaw(_) | MergeDecision::LineagePrecedence => {
                    if reason != MergeDecision::ManualResolution {
                        reason = why;
                    }
                }
                MergeDecision::KeptTarget
                | MergeDecision::TookSource
                | MergeDecision::Converged => {
                    if reason == MergeDecision::Converged {
                        reason = why;
                    }
                }
            }
        }
        Ok(if check_all_bases_agree(&outcomes) {
            // The transfer uses the first base's agreed outcome. A retained
            // choice that outcome did not use cannot replace its events.
            let (resolution, decision) = first.ok_or(Error::Corrupt("merge without a base"))?;
            if decision == MergeDecision::ManualResolution
                && let Some(side) = choice
            {
                shared.resolve(key, side);
            }
            Some((resolution, reason))
        } else {
            None
        })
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

fn cell_of(side: &Option<Atom>) -> Option<StoredCell> {
    side.as_ref().map(|atom| atom.cell().clone())
}

/// One key against one base: unchanged on the source keeps the target's,
/// unchanged on the target takes the source's, and both changed is the
/// caller's choice, the aspect's law, or a conflict; with the outcome the
/// bases must agree on.
fn decide(
    (aspect, key): (Option<&crate::AspectDecl>, &RowKey),
    sides: Sides<'_>,
    (choice, target_lineage): (Option<Side>, bool),
    overlap: i128,
) -> Result<(Decision, MergeDecision), Error> {
    let (base, target, source) = sides;
    let law = aspect.map(crate::AspectDecl::merge);
    let (kept_target, took_source) = (
        (Ok(None), FieldOutcome::Target),
        (Ok(Some(cell_of(source))), FieldOutcome::Source),
    );
    // Sides agreeing against this base keep the target's: against a base
    // lacking a counter, equal counts are two equal creations.
    if agree(law, std::slice::from_ref(base), (target, source)) {
        return Ok((kept_target, MergeDecision::Converged));
    }
    // A shared increment and an independent offset can net to zero.
    // Weigh the overlap before taking either unchanged-side shortcut.
    if overlap != 0
        && let Some(counter) = aspect.filter(|d| d.merge() == MergeLaw::DeltaSum)
        && base.is_some()
        && target.is_some()
        && source.is_some()
    {
        return Ok(match choice {
            Some(Side::Target) => (kept_target, MergeDecision::ManualResolution),
            Some(Side::Source) => (took_source, MergeDecision::ManualResolution),
            None => (
                by_law(counter, sides, overlap),
                MergeDecision::AutoLaw(counter.merge()),
            ),
        });
    }
    // The source is always one history with the base: a merge's or an
    // adoption's descends from it, a pick's commit is its child, and a
    // revert's parent is its parent.
    let one_side = |decision| {
        if is_lineage_row(key) {
            MergeDecision::LineagePrecedence
        } else {
            decision
        }
    };
    if kept(law, base, source, true) {
        return Ok((kept_target, one_side(MergeDecision::KeptTarget)));
    }
    if kept(law, base, target, target_lineage) {
        return Ok((took_source, one_side(MergeDecision::TookSource)));
    }
    // A replay's base retirement may have landed at a different clock.
    // Against a true ancestor a later retirement is a historical change.
    if !target_lineage
        && is_lineage_row(key)
        && let (Some(base), Some(target)) = (base, target)
        && Record::decode(target.cell())?.matches_landing(Record::decode(base.cell())?)
    {
        return Ok((took_source, MergeDecision::LineagePrecedence));
    }
    Ok(match choice {
        Some(Side::Target) => (kept_target, MergeDecision::ManualResolution),
        Some(Side::Source) => (took_source, MergeDecision::ManualResolution),
        None => auto_resolve(aspect, key, sides)?,
    })
}

fn auto_resolve(
    aspect: Option<&crate::AspectDecl>,
    key: &RowKey,
    sides: Sides<'_>,
) -> Result<(Decision, MergeDecision), Error> {
    let (base, target, source) = sides;
    let conflict = |kind| (Err(kind), FieldOutcome::BothModified);
    if is_lineage_row(key) {
        let (base, target, source) = (cell_of(base), cell_of(target), cell_of(source));
        if only_holder_scopes(target.as_ref(), source.as_ref())? {
            return Ok((
                (Ok(None), FieldOutcome::Target),
                MergeDecision::LineagePrecedence,
            ));
        }
        return Ok((
            match resolve_lineage(base.as_ref(), target.as_ref(), source.as_ref())? {
                NameResolution::Target => (Ok(None), FieldOutcome::Target),
                NameResolution::Source => (Ok(Some(source)), FieldOutcome::Source),
                NameResolution::Conflict => conflict(ConflictKind::Naming),
                NameResolution::OccurrenceCollision => conflict(ConflictKind::OccurrenceCollision),
            },
            MergeDecision::LineagePrecedence,
        ));
    }
    if target.is_none() || source.is_none() {
        return Ok((
            conflict(ConflictKind::ModifyDelete),
            MergeDecision::ManualResolution,
        ));
    }
    Ok(match aspect {
        Some(law) => (by_law(law, sides, 0), MergeDecision::AutoLaw(law.merge())),
        None => (
            conflict(ConflictKind::BothModified),
            MergeDecision::ManualResolution,
        ),
    })
}
