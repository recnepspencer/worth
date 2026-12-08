use worth_foundational::facade::{
    AspectKey, AspectValue, ContractValidatedAspectValueView, FieldKey, InlineBytes, KmsError,
    KmsScopeName, SecretCustodyDenial, SecretField, SecretFieldBinding,
};
use worth_query_admission::facade::authenticated_principal::{
    WorthQueryAuthenticatedExternalPrincipal, WorthQueryRequestScope,
};
use worth_query_declaration::facade::application_schema::{
    fragment::{RecordSelection, SecretFieldValueBinding},
    ApplicationBindingContext, ApplicationSchema,
};
use worth_query_execution_attempt::facade::ports::AuthenticatedPrincipalInternalPort as _;
use worth_query_execution_runtime::facade::request_execution::WorthQueryAdvancementPhase;
use worth_relational::facade::identity::EntityId;

use crate::domain_computation::authorization::admission::admit_request;
use crate::domain_computation::authorization::eligibility::prepared::{
    with_relational, PreparedEligibility,
};
use crate::domain_computation::authorization::eligibility::{
    SecretRevealDenial, WorthQueryAbilityEligibilityDenial, WorthQueryAbilityKey,
    WorthQueryEligibilityBasis, WorthQueryEligibilityQuestion,
};
use crate::domain_computation::primary_graph::{
    application_query::ApplicationQueryNativeAccess, WorthQueryPrimaryGraphApplicationRuntime,
};

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Resolves and checks both abilities against one selected committed basis.
    pub fn with_admitted_secret_envelope<C, A, Key, Col, T: 'static, Output>(
        &self,
        phase: &WorthQueryAdvancementPhase<'_>,
        basis: WorthQueryEligibilityBasis<'_>,
        principal: &WorthQueryAuthenticatedExternalPrincipal<S>,
        request: &WorthQueryRequestScope,
        key: &WorthQueryEligibilityQuestion<S, C, A, Key>,
        column: Col,
        open: impl FnOnce(
            &dyn worth_foundational::facade::KeyManagementProvider,
            SecretFieldBinding<'_>,
            &InlineBytes,
        ) -> Result<Output, SecretCustodyDenial>,
    ) -> Result<Output, SecretRevealDenial>
    where
        C: ApplicationBindingContext<S>,
        Key: RecordSelection,
        Key::Value: Clone,
        Col: RecordSelection<
            Entity = Key::Entity,
            Value = SecretField<T>,
            Binding = SecretFieldValueBinding<T>,
        >,
    {
        use SecretRevealDenial as Denial;
        if key.ability().ability() != "Read" || key.ability().scope_entity() != column.entity() {
            return Err(Denial::AccessDenied);
        }
        let field = column
            .installed(self.installed_schema().value_bindings().fragments())
            .ok()
            .and_then(|column| column.secret())
            .ok_or(Denial::AccessDenied)?;
        let read_secret =
            WorthQueryAbilityKey::named(field.read_secret_ability, field.ability_scope);
        let secret = self
            .with_eligibility_question(phase, basis, request, key, |prepared, native| {
                let principal = prepared
                    .resolve_asker(native, principal)
                    .map_err(WorthQueryAbilityEligibilityDenial::Asker)?;
                let head = prepared.basis_on(native, prepared.head)?;
                let id = principal.principal_entity_id();
                if !prepared.decide(native, &head, id, prepared.requirement)? {
                    return Ok(Err(Denial::AccessDenied));
                }
                admit_request(request, read_secret.ability())
                    .map_err(WorthQueryAbilityEligibilityDenial::Authorization)?;
                let requirement = prepared.requirement_of(read_secret)?;
                if !prepared.decide(native, &head, id, requirement)? {
                    return Ok(Err(Denial::AccessDenied));
                }
                read_envelope(prepared, native, head.scope_entity(), column)
            })
            .map_err(Denial::Authorization)??;
        let (home, provider) =
            self.secret_custody()
                .ok_or(Denial::Custody(SecretCustodyDenial::KmsUnavailable(
                    KmsError::Unavailable,
                )))?;
        let scope = KmsScopeName::new(field.kms_scope).ok_or(Denial::AccessDenied)?;
        let binding = SecretFieldBinding {
            home,
            entity: worth_foundational::facade::EntityId::new(
                worth_foundational::facade::PartitionId::new(secret.0.partition_value()),
                secret.0.local_slot_value(),
                secret.0.generation_value(),
            ),
            aspect: column.aspect(),
            field: column.field(),
            scope: &scope,
        };
        open(&**provider, binding, &secret.1).map_err(Denial::Custody)
    }
}

fn read_envelope<S, C, Key>(
    prepared: &PreparedEligibility<'_, '_, S, C, Key>,
    native: &mut ApplicationQueryNativeAccess<'_>,
    entity: EntityId,
    column: impl RecordSelection<Entity = Key::Entity>,
) -> Result<Result<(EntityId, InlineBytes), SecretRevealDenial>, WorthQueryAbilityEligibilityDenial>
where
    S: ApplicationSchema,
    C: ApplicationBindingContext<S>,
    Key: RecordSelection,
{
    use SecretRevealDenial::ReadUnavailable;
    let Some(aspect) = AspectKey::new(column.aspect()) else {
        return Ok(Err(ReadUnavailable));
    };
    let Some(field) = FieldKey::new(column.field()) else {
        return Ok(Err(ReadUnavailable));
    };
    let execution = prepared.execution;
    let snapshot = prepared
        .head
        .request_basis()
        .application_basis()
        .snapshot_handle();
    with_relational(
        prepared.runtime,
        execution,
        native,
        column.entity(),
        |_, runtime| {
            let disclosure = runtime
                .read_truth()
                .project_snapshot_in_request(snapshot, execution)
                .ok()
                .flatten()
                .and_then(|projection| {
                    projection
                        .read_exact_entity_state(execution, entity, |_, state| {
                            let held = state?.get(&aspect)?;
                            let ContractValidatedAspectValueView::Struct(fields) = held.view()
                            else {
                                return None;
                            };
                            match fields.get(&field)? {
                                AspectValue::InlineBytes(bytes) => Some((entity, bytes.clone())),
                                _ => None,
                            }
                        })
                        .ok()
                        .flatten()
                        .flatten()
                });
            Ok(disclosure.ok_or(ReadUnavailable))
        },
    )
}
