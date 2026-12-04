//! Read an installed observation against the actual unpublished image, using C authority.
use super::*;
use crate::domain_computation::authorization::{
    admission::operation_observation::OperationScopeObservation,
    operation_admission::conventional,
    operation_progression::authority_validation::{
        bind_conventional_preconditions, validate_conventional_operation,
    },
};
use crate::domain_computation::primary_graph::application_contribution::authored_edit::{
    AuthoredEditStageContext, AuthoredStageImage,
};
use crate::domain_computation::primary_graph::ordinary_read::reading_execution::AppliedReadingImage;
use worth_query_declaration::facade::application_schema::ApplicationScalarValueBinding as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphInternalPort as _;
use worth_query_execution_runtime::facade::ports::{
    AdvancementPhaseInternalPort as _, ProductBranchLeaseInternalPort as _,
};

impl<S: ApplicationSchema> AuthoredEditStageContext<'_, '_, '_, S> {
    pub fn read_edit_image<R>(
        &self,
        branch: WorthQueryProductBranch,
        caller: &WorthQueryAuthenticatedExternalPrincipal<S>,
        request: &WorthQueryRequestScope,
        root: &RootValue<S, R>,
        parameters: &R::Parameters,
        image: AuthoredStageImage<'_>,
    ) -> Result<Arc<R::Value>, WorthQuerySessionReadingDenial<R::Stopped>>
    where
        R: WorthQuerySessionReading<S>,
        R::Parameters: Serialize,
        R::Value: Send + Sync + 'static,
        ReadInput<S, R>: 'static,
    {
        use WorthQueryEntityResolutionDenialKind::Refused;
        use WorthQueryEntityResolutionRefusalKind as RootRefusal;
        use WorthQuerySessionReadingDenial as Denial;
        let app = self.application();
        let phase = self.phase();
        let schema = app.installed_schema();
        let binding = schema
            .principal_binding(R::Context::principal_binding())
            .map_err(Denial::PrincipalBinding)?;
        let operation = schema
            .installed_operation::<R::Operation, ReadInput<S, R>>(
                ApplicationOperationRef::from_declaration(),
            )
            .map_err(Denial::Operation)?;
        let selected = app
            .on_branch(branch)
            .select(phase)
            .map_err(Denial::Branch)?;
        let product = selected.product();
        if image
            .applied
            .candidate_identity()
            .proposal()
            .branch_observation()
            != product.relational_basis().reference()
        {
            return Err(Denial::Root(WorthQueryEntityResolutionDenial::new(
                Refused(RootRefusal::ForeignResolutionTruth),
                R::root().field(),
            )));
        }
        let execution = phase
            .request_for_source(
                product
                    .relational_basis()
                    .observation()
                    .identity()
                    .runtime_instance_id(),
            )
            .map_err(|_| {
                Denial::Root(WorthQueryEntityResolutionDenial::new(
                    Refused(RootRefusal::ForeignPhase),
                    R::root().field(),
                ))
            })?;
        let principal = selected
            .resolve_authenticated_principal(
                phase,
                &binding,
                caller,
                request,
                WorthQueryPrincipalResolutionMode::Ordinary,
            )
            .map_err(Denial::Principal)?;
        let field = R::root();
        let encode_denial = || {
            Denial::Root(WorthQueryEntityResolutionDenial::new(
                Refused(RootRefusal::ValueEncodingRejected),
                field.field(),
            ))
        };
        <R::Root as RecordSelection>::Binding::validate(root).map_err(|_| encode_denial())?;
        let encoded =
            <R::Root as RecordSelection>::Binding::encode(root).map_err(|_| encode_denial())?;
        let graph = app.runtime.primary_graph().ok_or_else(|| {
            Denial::Root(WorthQueryEntityResolutionDenial::new(
                Refused(RootRefusal::PrimaryGraphNotInstalled),
                field.field(),
            ))
        })?;
        let scope = graph
            .retain_entity_resolution_context()
            .resolve_applied_identity::<S, R::Scope>(
                &execution,
                image.before,
                image.applied,
                field.entity(),
                field.aspect(),
                field.field(),
                &encoded,
            )
            .map_err(Denial::Root)?;
        let admitted =
            validate_conventional_operation(app, product, &principal, &scope, &operation, request)
                .map_err(Denial::Authorization)?;
        let bound =
            bind_conventional_preconditions(admitted, TypedMutationPreconditions::default())
                .map_err(Denial::Authorization)?;
        let admission = conventional::transition_at(
            &execution,
            bound,
            OperationScopeObservation::Applied {
                before: image.before,
                candidate: image.applied,
            },
        )
        .map_err(Denial::Authorization)?;
        app.mutation_projection
            .read_admitted_reading::<R, _>(AdmittedReading {
                phase,
                runtime: app.product_runtime(),
                admission,
                retained: Some(product),
                applied: Some(AppliedReadingImage {
                    before: image.before,
                    current: image.applied,
                }),
                parameters,
            })
            .map_err(Denial::Reading)
    }
}
