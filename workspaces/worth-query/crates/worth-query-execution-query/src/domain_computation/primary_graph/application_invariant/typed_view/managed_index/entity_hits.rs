//! Type the physical Source slots and apply the current phase's scope policy.
use super::super::super::WorthQueryApplicationInvariantEntityBinding as Binding;
use super::super::{
    ViewPosture, WorthQueryApplicationInvariantEntity as Entity,
    WorthQueryInvariantAccessDenial as Access, WorthQueryInvariantAccessDenialKind as Kind,
};
use super::{
    invariant_read::ReadPosture, ApplicationInvariantAdmissionAccess as Admission,
    ApplicationManagedIndexBinding, ApplicationQueryBinding, ApplicationSchema,
    CustomInvariantReadBudget, EntityId, ManagedSourceValue, WorthQueryApplicationProjection,
    WorthQueryInvariantManagedIndexRead, WorthQueryManagedIndexInvariantDenial as Denial,
    WorthQueryManagedIndexProbeValue,
};
use std::marker::PhantomData;

pub(super) fn admit_hit(
    admission: &Admission,
    budget: CustomInvariantReadBudget<'_>,
    id: EntityId,
) -> Result<(), Denial> {
    budget.checkpoint(1).map_err(|cause| {
        Denial::Access(Access::from_native_read(
            cause,
            "managed index source entity",
        ))
    })?;
    admission.entity(id, budget).map_err(Denial::Access)
}

impl<S, I> WorthQueryInvariantManagedIndexRead<'_, '_, S, I>
where
    S: ApplicationSchema,
    I: ApplicationManagedIndexBinding<S>,
    ManagedSourceValue<S, I>:
        WorthQueryApplicationProjection<S, <I::SourceBinding as ApplicationQueryBinding<S>>::Query>,
{
    /// Return Source entities and their projections in canonical Source slot order.
    ///
    /// Preparation admits matching entities for typed field reads and relation
    /// traversal. Evaluation refuses if any hit is outside the frozen scope.
    /// The binding must name the declared Source row kind. Each hit adds one
    /// scope check to the existing provider query, without enumerating other rows.
    pub fn query_entities(
        &self,
        entity: &Binding<S, I::Entity>,
        probe: &WorthQueryManagedIndexProbeValue<S, I>,
    ) -> Result<Vec<(Entity<S, I::Entity>, ManagedSourceValue<S, I>)>, Denial> {
        let binding = &self.pair.prepared.binding;
        if entity.binding_identity != binding.binding_identity {
            return Err(Denial::Access(Access::new(
                Kind::ForeignBinding,
                "managed index source entity",
            )));
        }
        self.require_source_kind()?;
        if entity.entity_kind != binding.program.row_kind() {
            return Err(Denial::Access(Access::new(
                Kind::WrongEntityKind,
                "managed index source entity",
            )));
        }
        let affinity = self.pair.observation.proposal_affinity();
        let posture = match self.posture {
            ReadPosture::Committed => ViewPosture::Committed,
            ReadPosture::Proposed => ViewPosture::Proposed,
        };
        self.query_hits(probe, &mut |id, value, budget| {
            admit_hit(self.pair.admission, budget, id)?;
            Ok((
                Entity {
                    entity_id: id,
                    kind: entity.entity_kind,
                    binding_identity: entity.binding_identity.clone(),
                    proposal_affinity: affinity,
                    posture,
                    _marker: PhantomData,
                },
                value,
            ))
        })
    }
}
