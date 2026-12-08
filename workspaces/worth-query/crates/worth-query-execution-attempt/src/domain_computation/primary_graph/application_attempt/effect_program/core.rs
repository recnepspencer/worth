//! Borrowed effect authoring state; runtime checks and mutation have one concrete owner.

use super::*;
use crate::domain_computation::primary_graph::value_decode::FieldEncoder;
use std::collections::BTreeSet;
use worth_foundational::facade::AspectFieldLocator;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::ColumnIdentity;
use worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus;
use worth_query_installation::facade::WorthQueryCompiledApplicationOperationContracts;
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::identity::KindId;
use worth_relational::facade::transactions::EntityReference;
pub mod aspect_removal;
mod blobs;
pub mod body_field;
pub mod entity;
mod exclusive_aspects;
pub mod field_write;
pub mod initialization;
pub mod relation;
mod relation_field_write;
pub mod relation_initialization;
pub mod retirement;
mod secret_fields;
pub mod selection;
pub(super) use entity::context_partition;
pub(super) use relation_initialization::CreatedRelation;

#[derive(Clone, Copy)]
pub(super) struct Target<'a> {
    pub reference: &'a EntityReference,
    pub entity: &'a str,
    pub created_effect: Option<usize>,
    pub program: &'a Arc<()>,
}
pub trait EffectEntityBorrowedExt {
    fn borrowed(&self) -> Target<'_>;
}
impl<S, E> EffectEntityBorrowedExt for WorthQueryApplicationEffectEntity<S, E> {
    #[inline(always)]
    fn borrowed(&self) -> Target<'_> {
        use worth_query_execution_lineage::facade::ports::EffectEntityInternalPort as _;
        Target {
            reference: self.reference(),
            entity: self.entity(),
            created_effect: self.created_effect(),
            program: self.program(),
        }
    }
}
pub(super) struct EffectCore<'a> {
    layout: &'a super::super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    program: &'a Arc<()>,
    request: &'a worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope,
    contracts: &'a WorthQueryCompiledApplicationOperationContracts,
    operation: &'a str,
    facts: &'a crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload,
    routes: &'a super::super::CompletedFactRoutes,
    effects: &'a mut Vec<WorthQueryApplicationRealizedEffect>,
    savepoints: &'a mut super::savepoint::AuthoringSavepoints,
    field_write_positions: &'a mut FieldWriteIndex,
    keys: &'a mut BTreeSet<(KindId, String)>,
    case_transitions: &'a mut super::case_transition::CaseTransitions,
    creation_partition: &'a mut Option<WorthQueryApplicationCreationPartition>,
    /// The admitted principal every relation link is checked against for
    /// self-grant; it carries no authority.
    principal: worth_query_execution_contracts::facade::WorthQueryOperationScopeEntityBinding,
}
impl<S, O, I, Scope> WorthQueryApplicationEffectProgramBuilder<S, O, I, Scope> {
    #[inline(always)]
    pub(crate) fn native_effects(&mut self) -> EffectCore<'_> {
        self.authoring.savepoints.body_changed();
        EffectCore {
            layout: &self.authoring.layout,
            program: &self.authoring.program,
            request: self.read_set.admission.publication_request(),
            contracts: self.read_set.admission.allowed_graph_contract(),
            operation: self.read_set.admission.operation(),
            case_transitions: &mut self.authoring.case_transitions,
            facts: &self.read_set.core.facts,
            routes: &self.read_set.core.effect_routes,
            effects: &mut self.authoring.effects,
            savepoints: &mut self.authoring.savepoints,
            field_write_positions: &mut self.authoring.field_write_positions,
            keys: &mut self.authoring.keys,
            creation_partition: &mut self.authoring.creation_partition,
            principal: self
                .read_set
                .admission
                .operation_scope_binding()
                .principal(),
        }
    }
}
impl EffectCore<'_> {
    pub fn validate_target(
        &self,
        target: Target<'_>,
        entity: &str,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let grant = target.created_effect.map_or(self.program, |position| {
            self.savepoints.creation_grant(self.program, position)
        });
        validate_target(grant, target, entity)
    }
    fn grant_created_target(&mut self, position: usize) -> Arc<()> {
        if !self.savepoints.is_active() {
            return Arc::clone(self.program);
        }
        let grant = Arc::new(());
        self.savepoints
            .creation_grants
            .insert(position, Arc::clone(&grant));
        grant
    }

    pub fn admit_program_target(
        &self,
        target: &ApplicationOperationProgramTarget,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        admit_target(self.contracts, self.operation, target)
    }
    pub fn field_locator(
        &self,
        entity: &str,
        aspect: &str,
        field: &str,
    ) -> Result<AspectFieldLocator, WorthQueryApplicationAttemptDenial> {
        field_locator(self.layout, entity, aspect, field)
    }
    fn require_field_observation(
        &self,
        id: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        require_field_observation(self.routes, self.facts, id, locator)
    }
    fn require_parent_not_removed(
        &self,
        entity: &str,
        id: EntityId,
        locator: &AspectFieldLocator,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        super::aspect_removal::require_parent_not_removed(
            self.field_write_positions,
            self.effects,
            entity,
            id,
            locator,
            |_| false,
        )
    }
    fn revise_effect(&mut self, position: usize) {
        self.savepoints
            .effect_changed(position, &self.effects[position]);
    }

    pub(super) fn reserve_effects(
        &mut self,
        additional: usize,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        if let Some(stop) = self.request.interruption() {
            use worth_query_admission::facade::authenticated_principal::WorthQueryRequestInterruption as Stop;
            return Err(denial(
                match stop {
                    Stop::Cancelled => WorthQueryApplicationAttemptDenialKind::Cancelled,
                    Stop::DeadlineExceeded => {
                        WorthQueryApplicationAttemptDenialKind::DeadlineExceeded
                    }
                },
                "effect program request stopped",
            ));
        }
        self.effects.try_reserve(additional).map_err(|_| {
            denial(
                WorthQueryApplicationAttemptDenialKind::AllocationDenied,
                "effect storage allocation refused",
            )
        })
    }
}
pub fn validate_target(
    program: &Arc<()>,
    target: Target<'_>,
    entity: &str,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if Arc::ptr_eq(target.program, program) && target.entity == entity {
        Ok(())
    } else {
        Err(denial(
            WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
            entity,
        ))
    }
}
pub(super) fn admit_target(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    operation: &str,
    target: &ApplicationOperationProgramTarget,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    if installed_contract_admits_program_target(contracts, target) {
        Ok(())
    } else {
        Err(denial(
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
            operation,
        ))
    }
}

pub(super) fn admit_initial_field(
    contracts: &WorthQueryCompiledApplicationOperationContracts,
    operation: &str,
    field: &ApplicationFieldBindingLocus,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    use crate::domain_computation::application_contract_admission::application_contract_admits_initial_field;
    if application_contract_admits_initial_field(contracts, field) {
        Ok(())
    } else {
        Err(denial(
            WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
            operation,
        ))
    }
}

pub fn field_locator(
    layout: &super::super::super::schema_layout::WorthQueryPrimaryGraphLayout,
    entity: &str,
    aspect: &str,
    field: &str,
) -> Result<AspectFieldLocator, WorthQueryApplicationAttemptDenial> {
    layout
        .field_locator(entity, aspect, field)
        .cloned()
        .ok_or_else(|| {
            denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                field,
            )
        })
}
pub(super) fn require_field_observation(
    routes: &super::super::CompletedFactRoutes,
    facts: &crate::domain_computation::primary_graph::application_checkpoint::facts::FactPayload,
    id: EntityId,
    locator: &AspectFieldLocator,
) -> Result<(), WorthQueryApplicationAttemptDenial> {
    match routes.observes_field(facts, id, locator) {
        Some(true) => Ok(()),
        Some(false) => Err(WorthQueryApplicationAttemptDenial::unobserved_field_write(
            id, locator,
        )),
        None => Err(denial(
            WorthQueryApplicationAttemptDenialKind::DecisionDependencyMismatch,
            "completed field observation backing",
        )),
    }
}

impl EffectEntityBorrowedExt
    for crate::domain_computation::primary_graph::fragment_view::ErasedCandidate
{
    fn borrowed(&self) -> Target<'_> {
        Target {
            reference: &self.reference,
            entity: &self.entity,
            program: &self.program,
            created_effect: self.created_effect,
        }
    }
}

pub mod case_transition;

pub mod fragment;
