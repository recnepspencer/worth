//! One entity against one base or by one edge, and the result every base must
//! share.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_merge_algebra::reconciler::{
    check_all_bases_agree, history_accounts_for, reconcile_field, ComparatorVerdict,
    CustomPolicyLaws, FieldOutcome, FieldSides, MergePolicy,
};
use worth_merge_algebra::SignedDelta;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;
use worth_runtime_world::facade::RetainedCommitRange;

use super::conflict::WorthQueryConflictKind as Kind;
use super::counters::{count, ledger, ranked, CounterLedger};
use super::explained::WorthQueryCounterTerms;
use super::intents::Birth;
use super::patch_edge::PatchEdge;
use super::policies::{ColumnPolicy, FieldRef, InstalledMergePolicies, WorthQueryComparedValues};
use super::records::{EntityState, HistoricalRecords};
use super::regions::{CommitTouches, MergeRegions};
use super::WorthQueryBranchMergeDenial as Denial;

/// One record on both heads and at each base, under the identities each names
/// it by.
pub(super) struct EntitySides {
    pub(super) target_id: EntityId,
    pub(super) source_id: EntityId,
    pub(super) target: Option<EntityState>,
    pub(super) source: Option<EntityState>,
    pub(super) bases: Vec<Option<EntityState>>,
    /// How the target would create it.
    pub(super) birth: Birth,
}

/// What one base says the merge does with an entity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum EntityOutcome {
    Keep,
    Create,
    Delete,
    Fields(BTreeMap<FieldRef, FieldOutcome>),
    Conflict(Kind),
}

/// What every base agrees the merge does.
pub(super) enum AgreedOutcome {
    Agreed(EntityOutcome, BTreeSet<FieldRef>),
    /// The bases do not even agree whether the record survives.
    Disagreed,
}

pub(super) struct EntityMerge<'a> {
    pub(super) policies: &'a InstalledMergePolicies,
    pub(super) history: &'a HistoricalRecords<'a>,
    pub(super) regions: &'a MergeRegions,
    pub(super) touches: &'a CommitTouches,
    /// The edge applied, where the draft is not a merge.
    pub(super) patch: Option<PatchEdge<'a>>,
}

impl EntityMerge<'_> {
    pub(super) fn reconcile(&self, sides: &EntitySides) -> Result<AgreedOutcome, Denial> {
        let outcomes = (0..sides.bases.len())
            .map(|base| self.against(sides, base))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(agree(outcomes))
    }

    fn against(&self, sides: &EntitySides, base: usize) -> Result<EntityOutcome, Denial> {
        let at_base = sides.bases[base].as_ref();
        Ok(match (at_base, &sides.target, &sides.source) {
            (_, Some(target), Some(source)) => {
                EntityOutcome::Fields(self.fields(sides, base, at_base, target, source)?)
            }
            (None, None, Some(_)) => EntityOutcome::Create,
            (Some(before), Some(target), None) if before.fields == target.fields => {
                EntityOutcome::Delete
            }
            (Some(_), Some(_), None) => EntityOutcome::Conflict(Kind::ModifyDelete),
            (Some(before), None, Some(source)) if before.fields != source.fields => {
                EntityOutcome::Conflict(Kind::DeleteModify)
            }
            _ => EntityOutcome::Keep,
        })
    }

    fn fields(
        &self,
        sides: &EntitySides,
        base: usize,
        at_base: Option<&EntityState>,
        target: &EntityState,
        source: &EntityState,
    ) -> Result<BTreeMap<FieldRef, FieldOutcome>, Denial> {
        // Every base's fields, so each base answers for the same ones.
        let held: BTreeSet<&FieldRef> = [Some(target), Some(source)]
            .into_iter()
            .chain(sides.bases.iter().map(Option::as_ref))
            .flatten()
            .flat_map(|state| state.fields.keys())
            .collect();
        held.into_iter()
            .map(|field| {
                let policy = self.policies.column(target.kind, field);
                let before = at_base.and_then(|state| state.fields.get(field));
                let compared = WorthQueryComparedValues {
                    base: before,
                    target: target.fields.get(field),
                    source: source.fields.get(field),
                };
                let mut images = images(compared, policy);
                if let Some(counter) = policy.counter {
                    (images.minimum, images.maximum) = counter.range();
                }
                let outcome = match self.patch {
                    Some(edge) => {
                        let added = match policy.policy {
                            MergePolicy::MonotonicCounter => {
                                self.events(sides, edge.range(), field)?
                            }
                            _ => CounterLedger::new(),
                        };
                        edge.field(policy.policy, &images, compared, added)?
                    }
                    None => {
                        if policy.policy == MergePolicy::MonotonicCounter {
                            self.count_events(sides, base, field, compared, &mut images)?;
                        }
                        reconcile_field(policy.policy, &images)
                    }
                };
                Ok((field.clone(), outcome))
            })
            .collect()
    }

    fn events(
        &self,
        sides: &EntitySides,
        range: &RetainedCommitRange,
        field: &FieldRef,
    ) -> Result<CounterLedger, Denial> {
        let named = BTreeSet::from([sides.target_id, sides.source_id]);
        ledger(self.history, range, self.touches, &named, field)
    }

    /// What each side added to a counter since the first base, or what the edge of
    /// a patch did.
    pub(super) fn counter_terms(
        &self,
        sides: &EntitySides,
        field: &FieldRef,
    ) -> Result<WorthQueryCounterTerms, Denial> {
        let (target, source) = match self.patch {
            Some(edge) => (
                CounterLedger::new(),
                self.events(sides, edge.range(), field)?,
            ),
            None => (
                self.events(sides, &self.regions.target_ranges()[0], field)?,
                self.events(sides, &self.regions.source_ranges()[0], field)?,
            ),
        };
        Ok(WorthQueryCounterTerms::of(&target, &source))
    }

    /// Give a counter the events each side added, and refuse where they do not
    /// account for every unit it changed by.
    fn count_events(
        &self,
        sides: &EntitySides,
        base: usize,
        field: &FieldRef,
        compared: WorthQueryComparedValues<'_>,
        images: &mut FieldSides,
    ) -> Result<(), Denial> {
        images.base_count = count(compared.base)?;
        let target = self.events(sides, &self.regions.target_ranges()[base], field)?;
        let source = self.events(sides, &self.regions.source_ranges()[base], field)?;
        (images.target_events, images.source_events) = ranked(&target, &source);
        let accounted = history_accounts_for(
            images.base_count,
            &images.target_events,
            count(compared.target)?,
        ) && history_accounts_for(
            images.base_count,
            &images.source_events,
            count(compared.source)?,
        );
        if accounted {
            Ok(())
        } else {
            Err(Denial::HistoryUnavailable)
        }
    }
}

fn images(compared: WorthQueryComparedValues<'_>, policy: ColumnPolicy) -> FieldSides {
    let image = |value: Option<&AspectValue>| value.map(canonical_aspect_value_bytes);
    let (base, target, source) = (
        image(compared.base),
        image(compared.target),
        image(compared.source),
    );
    let asked = match policy.policy {
        MergePolicy::Custom(CustomPolicyLaws::TargetBiased) => true,
        // A symmetric comparator decides only what the values do not.
        MergePolicy::Custom(CustomPolicyLaws::Symmetric) => {
            target != source && target != base && source != base
        }
        _ => false,
    };
    let decide = |target, source| match policy.comparator.filter(|_| asked) {
        None => ComparatorVerdict::Conflict,
        Some((_, comparator)) => comparator(WorthQueryComparedValues {
            base: compared.base,
            target,
            source,
        }),
    };
    FieldSides {
        base,
        target,
        source,
        base_count: SignedDelta::ZERO,
        target_events: Vec::new(),
        source_events: Vec::new(),
        minimum: SignedDelta::ZERO,
        maximum: SignedDelta::ZERO,
        tags: Vec::new(),
        verdict: decide(compared.target, compared.source),
        exchanged_verdict: decide(compared.source, compared.target),
    }
}

/// The result every base reaches, or where they part.
fn agree(mut outcomes: Vec<EntityOutcome>) -> AgreedOutcome {
    if outcomes.len() == 1 {
        let only = outcomes.pop().expect("one base answered");
        return AgreedOutcome::Agreed(only, BTreeSet::new());
    }
    let by_field: Option<Vec<_>> = outcomes
        .iter()
        .map(|outcome| match outcome {
            EntityOutcome::Fields(fields) => Some(fields),
            _ => None,
        })
        .collect();
    match by_field {
        Some(by_field) => {
            let fields = by_field[0].keys().filter(|field| {
                let answers = by_field.iter().map(|fields| fields[*field].clone());
                !check_all_bases_agree(&answers.collect())
            });
            let parted = fields.cloned().collect();
            AgreedOutcome::Agreed(outcomes.swap_remove(0), parted)
        }
        None if outcomes.windows(2).all(|pair| pair[0] == pair[1]) => {
            AgreedOutcome::Agreed(outcomes.swap_remove(0), BTreeSet::new())
        }
        None => AgreedOutcome::Disagreed,
    }
}
