//! Installed body reads use the ordinary tracked field-decision boundary.
use super::ApplicationSchema;
use super::WorthQueryApplicationOperationInvariantProjectionReader;
use super::WorthQueryInvariantDecisionPlanDenial;
use super::WorthQueryInvariantDecisionPlanDenialKind;
use super::WorthQueryInvariantEntityIdentity;
use crate::domain_computation::primary_graph::handler::outcome::HandlerExecutionDenial;
use crate::domain_computation::primary_graph::operation_body::BodyFieldExpectation;
use crate::domain_computation::primary_graph::operation_body::PreparedBodySource;
use crate::domain_computation::primary_graph::operation_body::WorthQueryCurrentBodyRequirementAssessment;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_operation::ApplicationMutationBinding;
use worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus;
use worth_query_installation::facade::WorthQueryInstalledApplicationMutationBinding;

impl<Schema: ApplicationSchema, Operation, const MUTABLE: bool>
    WorthQueryApplicationOperationInvariantProjectionReader<'_, '_, Schema, Operation, MUTABLE>
{
    /// The installed Entity-read contract admits this dynamic body selector.
    ///
    /// ```
    /// use worth_query_declaration::facade::application_schema::ApplicationSchema;
    /// use worth_query_execution_lineage::facade::primary_graph::{
    ///     ordinary_read::projection::InspectProjectionReader, WorthQueryInvariantEntityIdentity,
    /// };
    /// fn inspect_scope<S: ApplicationSchema, O, E>(
    ///     reader: &mut InspectProjectionReader<'_, '_, S, O>,
    ///     root: &WorthQueryInvariantEntityIdentity<S, E>,
    /// ) {
    ///     let _ = reader.body_scope_entity(root);
    /// }
    /// ```
    /// Completed decision capture, not the target token, observes its liveness.
    pub fn body_scope_entity<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
    ) -> Result<(), WorthQueryInvariantDecisionPlanDenial> {
        self.require_named_decision_entity(identity, identity.entity_name())
    }

    /// Describes the installed operation's preconditions at this authorized
    /// observation. The projection result does not retain mutation authority.
    pub fn inspect_body_requirements<Entity, Binding>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        installed: &WorthQueryInstalledApplicationMutationBinding<Schema, Binding>,
        execution: &crate::domain_computation::primary_graph::application_contribution::QueryRequestExecution<'_>,
    ) -> Result<WorthQueryCurrentBodyRequirementAssessment, HandlerExecutionDenial>
    where
        Binding: ApplicationMutationBinding<Schema, Operation = Operation>,
    {
        if self.admission_identity.is_none()
            || installed.operation().binding_identity() != self.binding_identity
        {
            return Err(HandlerExecutionDenial::new(
                WorthQueryInvariantDecisionPlanDenial::new(
                    WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity,
                    Binding::IDENTITY,
                ),
            ));
        }
        let body = installed.operation().body().ok_or_else(|| {
            HandlerExecutionDenial::new(WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::UndeclaredDecisionTarget,
                Binding::IDENTITY,
            ))
        })?;
        crate::domain_computation::primary_graph::operation_body::evaluate_requirements(
            self, identity, body, execution,
        )
    }

    pub fn body_field<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        expected: BodyFieldExpectation<'_>,
    ) -> Result<bool, HandlerExecutionDenial> {
        let locator = self
            .tracked_body_locator(identity, field)
            .map_err(HandlerExecutionDenial::new)?;
        self.reader
            .body_scalar_matches(identity, &locator, expected)
    }

    pub fn body_value<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        capture: impl FnOnce(&AspectValue) -> Result<PreparedBodySource, HandlerExecutionDenial>,
    ) -> Result<Option<PreparedBodySource>, HandlerExecutionDenial> {
        let locator = self
            .tracked_body_locator(identity, field)
            .map_err(HandlerExecutionDenial::new)?;
        self.reader.body_scalar_capture(identity, &locator, capture)
    }
    pub fn body_field_equivalent<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
        expected: Option<&AspectValue>,
        execution: &crate::domain_computation::primary_graph::application_contribution::QueryRequestExecution<'_>,
    ) -> Result<bool, HandlerExecutionDenial> {
        let locator = self
            .tracked_body_locator(identity, field)
            .map_err(HandlerExecutionDenial::new)?;
        let required = !self
            .reader
            .layout
            .field_is_optional(field.entity(), &locator);
        self.reader
            .body_scalar_equivalent(identity, &locator, expected, required, execution)
    }

    pub fn body_principal_value(
        &mut self,
        field: &ApplicationFieldBindingLocus,
        capture: impl FnOnce(&AspectValue) -> Result<PreparedBodySource, HandlerExecutionDenial>,
    ) -> Result<Option<PreparedBodySource>, HandlerExecutionDenial> {
        let identity = self.body_principal_identity(field)?;
        self.body_value(&identity, field, capture)
    }

    pub fn body_principal_identity(
        &mut self,
        field: &ApplicationFieldBindingLocus,
    ) -> Result<WorthQueryInvariantEntityIdentity<Schema, ()>, HandlerExecutionDenial> {
        let refused = || {
            HandlerExecutionDenial::new(WorthQueryInvariantDecisionPlanDenial::new(
                WorthQueryInvariantDecisionPlanDenialKind::ForeignIdentity,
                field.entity(),
            ))
        };
        // The answer is this principal's alone.
        self.reader.native.untracked();
        let entity_id = self.admitted_principal.ok_or_else(refused)?;
        let kind = self
            .reader
            .layout
            .entity_kind(field.entity())
            .ok_or_else(refused)?;
        // Only this projection's actual admitted principal mints this identity.
        let identity = WorthQueryInvariantEntityIdentity::<Schema, ()> {
            entity_id,
            kind,
            entity: std::sync::Arc::from(field.entity()),
            authority_identity: self.reader.authority_identity,
            phase: self
                .reader
                .native
                .candidate_identity()
                .map(|id| id.qualification()),
            _marker: std::marker::PhantomData,
        };
        self.reader.realized_scope.record(entity_id);
        Ok(identity)
    }

    pub(crate) fn tracked_body_locator<Entity>(
        &mut self,
        identity: &WorthQueryInvariantEntityIdentity<Schema, Entity>,
        field: &ApplicationFieldBindingLocus,
    ) -> Result<worth_foundational::facade::AspectFieldLocator, WorthQueryInvariantDecisionPlanDenial>
    {
        self.native_decision()
            .tracked_field(identity.native_identity(), field)
    }
}
