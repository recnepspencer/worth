//! Declare and authorize the exact field before decoding its selected value.
use super::{action::FieldOf, GlobalQueryApplication, GlobalQueryDenial};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::ContractValidatedAspectValueView;
use worth_query_admission::facade::authenticated_principal::WorthQueryAuthenticatedExternalPrincipal;
use worth_query_declaration::facade::{
    application_operation::{ApplicationMutationBinding, ApplicationMutationScopeResolution},
    application_schema::{
        fragment::{Fragment, Global, RecordSelection},
        ApplicationReadableScalarValueBinding, ApplicationSchema,
    },
    authentication::WorthQueryExternalPrincipalIdentity,
};
use worth_query_installation::facade::WorthQueryOperationGraphReadScope;
use worth_runtime_world::facade::{GlobalRelationalRead, SubstrateSeq};

/// A field observation and the two global revisions used to authorize and read it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlobalFieldRead<T> {
    pub value: Option<T>,
    pub sequence: SubstrateSeq,
    pub principal_sequence: SubstrateSeq,
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub fn read_field<B, F>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        selected: &GlobalRelationalRead<'_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        forkers: &[WorthQueryExternalPrincipalIdentity],
        scope: B::ScopeBinding,
        field: F,
    ) -> Result<GlobalFieldRead<F::Value>, GlobalQueryDenial>
    where
        B: ApplicationMutationBinding<S>,
        B::ScopeBinding: ApplicationMutationScopeResolution<S, B::PrincipalIdentity>,
        <FieldOf<S, B> as RecordSelection>::Fragment: Fragment<Truth = Global>,
        F: RecordSelection<Entity = <FieldOf<S, B> as RecordSelection>::Entity>,
        F::Fragment: Fragment<Truth = Global>,
    {
        use GlobalQueryDenial as Denial;
        let installed = self
            .installation
            .schema
            .installed_mutation_binding::<B>()
            .map_err(Denial::OperationBinding)?;
        let allowed = installed
            .operation()
            .contracts()
            .graph_reads()
            .field_read_scopes(field.entity(), field.aspect())
            .any(|(_, _, read)| {
                matches!(read, WorthQueryOperationGraphReadScope::NativeProjection(read)
                    if read.admits_field_str(field.field()))
            });
        if !allowed
            || installed
                .operation()
                .contracts()
                .authorization()
                .requires_capability()
        {
            return Err(Denial::AuthorizationDenied);
        }
        let column = self
            .installation
            .layout
            .field(field.entity(), field.aspect(), field.field())
            .ok_or(Denial::InvalidRecord)?;
        field
            .installed(self.installation.schema.value_bindings().fragments())
            .map_err(|_| Denial::InvalidRecord)?;
        let current = self.world.snapshot().map_err(Denial::from)?;
        let authorization =
            self.authorize::<B>(request, &current, selected, principal, forkers, scope)?;
        let value = selected
            .visibility()
            .read_exact_entity_state(request, authorization.scope.entity, |_, state| {
                let value = state.and_then(|state| state.get(column.locator.aspect().aspect_key()));
                let Some(value) = value else {
                    return Ok(None);
                };
                let value = match value.view() {
                    ContractValidatedAspectValueView::Scalar(value) => Some(value),
                    ContractValidatedAspectValueView::Struct(value) => {
                        value.get(&column.locator.field_path().fields()[0])
                    }
                };
                value
                    .map(F::Binding::decode)
                    .transpose()
                    .map_err(|_| Denial::InvalidRecord)
            })
            .map_err(|_| Denial::InvalidRecord)?
            .unwrap_or(Ok(None))?;
        Ok(GlobalFieldRead {
            value,
            sequence: selected.rev().sequence(),
            principal_sequence: authorization.principal_sequence,
        })
    }
}
