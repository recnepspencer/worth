//! One entity against one base or by one edge, and the result every base must
//! share.
use std::collections::{BTreeMap, BTreeSet};

use worth_merge_algebra::reconciler::{check_all_bases_agree, FieldOutcome};
use worth_relational::facade::identity::EntityId;

use super::conflict::WorthQueryConflictKind as Kind;
use super::counters::CounterRecords;
use super::explained::WorthQueryCounterTerms;
use super::field_merge::FieldMerge;
use super::intents::Birth;
use super::policies::{FieldRef, InstalledMergePolicies, WorthQueryComparedValues};
use super::records::EntityState;
use super::WorthQueryBranchMergeDenial as Denial;

/// One record on both heads and at each base, under the identities each names
/// it by.
pub(super) struct EntitySides {
    pub(super) target_id: EntityId,
    pub(super) source_id: EntityId,
    pub(super) target: Option<EntityState>,
    pub(super) source: Option<EntityState>,
    pub(super) bases: Vec<Option<EntityState>>,
    pub(super) virtual_bases: Option<Vec<Option<EntityState>>>,
    /// How the target would create it.
    pub(super) birth: Birth,
}

impl EntitySides {
    pub(super) fn comparison_bases(&self) -> &[Option<EntityState>] {
        self.virtual_bases.as_deref().unwrap_or(&self.bases)
    }

    pub(super) fn base_disputes(&self, field: &FieldRef) -> bool {
        self.virtual_bases.as_deref().is_some_and(|bases| {
            super::field_merge::disputed(
                bases
                    .iter()
                    .map(|base| base.as_ref().and_then(|record| record.fields.get(field))),
            )
        })
    }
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
    pub(super) fields: FieldMerge<'a>,
}

impl EntityMerge<'_> {
    pub(super) fn reconcile(&self, sides: &EntitySides) -> Result<AgreedOutcome, Denial> {
        let outcomes = (0..sides.comparison_bases().len())
            .map(|base| self.against(sides, base))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(agree(outcomes))
    }

    fn against(&self, sides: &EntitySides, base: usize) -> Result<EntityOutcome, Denial> {
        let at_base = sides.comparison_bases()[base].as_ref();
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
        let held = super::field_merge::field_keys(
            &target.fields,
            &source.fields,
            sides
                .bases
                .iter()
                .chain(sides.virtual_bases.iter().flatten())
                .flatten()
                .map(|state| &state.fields),
        );
        held.into_iter()
            .map(|field| {
                let policy = self.policies.column(target.kind, field);
                let compared = |base| WorthQueryComparedValues {
                    base,
                    target: target.fields.get(field),
                    source: source.fields.get(field),
                };
                let named = CounterRecords::Entities([sides.target_id, sides.source_id]);
                let outcome = if policy.counter.is_some() && sides.virtual_bases.is_some() {
                    let recorded = sides.bases.iter().map(|base| {
                        compared(base.as_ref().and_then(|record| record.fields.get(field)))
                    });
                    self.fields
                        .reconcile_counter(policy, field, named, recorded)?
                } else if sides.base_disputes(field) {
                    if target.fields.get(field) == source.fields.get(field) {
                        FieldOutcome::Target
                    } else {
                        FieldOutcome::BothModified
                    }
                } else {
                    let value = at_base.and_then(|record| record.fields.get(field));
                    self.fields
                        .reconcile(policy, base, field, compared(value), named)?
                };
                Ok((field.clone(), outcome))
            })
            .collect()
    }

    pub(super) fn counter_terms(
        &self,
        sides: &EntitySides,
        field: &FieldRef,
    ) -> Result<WorthQueryCounterTerms, Denial> {
        self.fields.counter_terms(
            CounterRecords::Entities([sides.target_id, sides.source_id]),
            field,
        )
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
