//! One key's merge result and the reason for it. Publication uses the
//! write and conflict, historical reads use the same decision without
//! supplying resolutions. Neither records the reason on disk.

use worth_authz::AbilityId;
use worth_merge::{check_all_bases_agree, FieldOutcome};

use super::laws::{agree, by_law, kept, law_of, Decision, Resolution, Sides};
use super::manual::manual_escalation;
use super::merge::{ConflictKind, MergeOutcome, MergeSides, Resolutions, Side};
use super::placement::{only_holder_scopes, Placements};
use crate::naming::{is_lineage_row, resolve_lineage, NameResolution, Record};
use crate::rows::{directory_key, Atom, Cell, RowKey, RowSpace};
use crate::schema::{AspectMerge, Schema};
use crate::Error;

/// How a field was reconciled against the merge bases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MergeDecision {
    Converged,
    KeptTarget,
    TookSource,
    AutoLaw(AspectMerge),
    ManualResolution,
    LineagePrecedence,
}

pub(crate) struct KeyResult {
    pub(super) resolution: Resolution,
    reason: Option<MergeDecision>,
}

impl MergeSides<'_> {
    /// Infer the decision observable in the landed snapshot. A conflict
    /// or a result overriding the automatic value required a resolution.
    pub(crate) fn explain(
        &self,
        schema: &Schema,
        key: &RowKey,
        landed: &RowSpace,
    ) -> Result<Option<MergeDecision>, Error> {
        let resolutions = Resolutions::new();
        let mut outcome = MergeOutcome::default();
        let moves = if key.bundled() {
            let directory = [directory_key(key.entity())].into();
            Placements::decide(schema, self, &directory, &resolutions, &mut outcome)?
        } else {
            Placements::default()
        };
        let result = self.resolve(schema, key, &moves, &resolutions, &mut outcome.resolved)?;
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
        resolved: &mut Vec<(RowKey, AbilityId)>,
    ) -> Result<KeyResult, Error> {
        let read = |rows: &RowSpace| rows.get(key);
        let (target, source) = (read(self.target)?, read(self.source)?);
        let bases = self
            .bases
            .iter()
            .map(|base| moves.base(base, key))
            .collect::<Result<Vec<_>, _>>()?;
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
        if scope_move || (target == source && bases.iter().all(|base| base == &source)) {
            return Ok(KeyResult {
                resolution: Ok(None),
                reason: None,
            });
        }
        let law = law_of(schema, key);
        let finish = |resolution: Resolution, reason| {
            let resolution = match resolution {
                Ok(None) if !keeps_target(&bases, &target, &source) => {
                    Ok(cell_of(&target).map(Some))
                }
                other => other,
            };
            KeyResult {
                resolution,
                reason: Some(reason),
            }
        };
        if agree(law, &bases, (&target, &source)) {
            return Ok(finish(Ok(None), MergeDecision::Converged));
        }
        let manual = |kind, choice| {
            let resolution = match choice {
                Some(Side::Target) => Ok(None),
                Some(Side::Source) => Ok(Some(cell_of(&source))),
                None => Err(kind),
            };
            finish(resolution, MergeDecision::ManualResolution)
        };
        if self.manual.escalates() {
            let cells: Vec<_> = bases.iter().map(cell_of).collect();
            let three = (&cells[..], &cell_of(&target), &cell_of(&source));
            if let Some(abilities) = manual_escalation(schema, key, self.manual, three) {
                let choice = moves.choice(key).or_else(|| resolutions.choice(key));
                let chosen = manual(ConflictKind::Manual, choice);
                if chosen.resolution.is_ok() {
                    resolved.extend(abilities.into_iter().map(|ability| (*key, ability)));
                }
                return Ok(chosen);
            }
        }
        if let Some(side) = moves.choice(key) {
            return Ok(manual(ConflictKind::PlacementConflict, Some(side)));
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
            self.agreement((law, key), &bases, (&target, &source), choice)?
        else {
            return Ok(manual(ConflictKind::BasesDisagree, choice));
        };
        Ok(finish(resolution, reason))
    }

    fn agreement(
        &self,
        (law, key): (Option<AspectMerge>, &RowKey),
        bases: &[Option<Atom>],
        (target, source): (&Option<Atom>, &Option<Atom>),
        choice: Option<Side>,
    ) -> Result<Option<(Resolution, MergeDecision)>, Error> {
        let mut outcomes = Vec::with_capacity(bases.len());
        let mut first = None;
        let mut reason = MergeDecision::Converged;
        for base in bases {
            let sides = (base, target, source);
            let ((resolution, kernel), why) =
                decide((law, key), sides, (choice, self.target_descends))?;
            first.get_or_insert(resolution);
            outcomes.push(kernel);
            // Equal outcomes can include a one-sided choice against one
            // base and a law against another. Retain the law in either order.
            match why {
                MergeDecision::AutoLaw(_)
                | MergeDecision::LineagePrecedence
                | MergeDecision::ManualResolution => reason = why,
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
            Some((first.ok_or(Error::Corrupt("merge without a base"))?, reason))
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

fn cell_of(side: &Option<Atom>) -> Option<Cell> {
    side.as_ref().map(|atom| atom.cell().clone())
}

/// One key against one base: unchanged on the source keeps the target's,
/// unchanged on the target takes the source's, and both changed is the
/// caller's choice, the aspect's law, or a conflict; with the outcome the
/// bases must agree on.
fn decide(
    (law, key): (Option<AspectMerge>, &RowKey),
    sides: Sides<'_>,
    (choice, target_lineage): (Option<Side>, bool),
) -> Result<(Decision, MergeDecision), Error> {
    let (base, target, source) = sides;
    let (kept_target, took_source) = (
        (Ok(None), FieldOutcome::Target),
        (Ok(Some(cell_of(source))), FieldOutcome::Source),
    );
    // Sides agreeing against this base keep the target's: against a base
    // lacking a counter, equal counts are two equal creations.
    if agree(law, std::slice::from_ref(base), (target, source)) {
        return Ok((kept_target, MergeDecision::Converged));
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
        None => auto_resolve(law, key, sides)?,
    })
}

fn auto_resolve(
    law: Option<AspectMerge>,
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
    Ok(match law {
        Some(law) => (by_law(law, sides), MergeDecision::AutoLaw(law)),
        None => (
            conflict(ConflictKind::BothModified),
            MergeDecision::ManualResolution,
        ),
    })
}
