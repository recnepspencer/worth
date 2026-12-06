//! Registry writes are bounded by the installed action's exact targets.
use super::{GlobalQueryApplication, GlobalQueryDenial, RegistryChange, RegistryMutation};
use crate::domain_computation::primary_graph::schema_layout::WorthQueryPrimaryPrincipalBindingLayout;
use worth_foundational::facade::AspectFieldLocator;
use worth_query_declaration::facade::{
    application_operation::ApplicationMutationBinding,
    application_schema::{fragment::RecordSelection, ApplicationSchema},
};
use worth_query_installation::facade::{
    WorthQueryOperationGraphReadScope as Read, WorthQueryOperationTouchScope as Touch,
};
use worth_relational::facade::{identity::KindId, indexes::DerivedIndexId};

pub(super) struct RegistryContract<'a> {
    pub(super) binding: &'a WorthQueryPrimaryPrincipalBindingLayout,
    pub(super) membership: KindId,
    pub(super) principal_index: DerivedIndexId,
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    pub(super) fn registry_contract<B: ApplicationMutationBinding<S>>(
        &self,
        directory: KindId,
        change: &RegistryChange,
    ) -> Result<RegistryContract<'_>, GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let layout = &self.installation.layout;
        let installed = self
            .installation
            .schema
            .installed_mutation_binding::<B>()
            .map_err(Denial::OperationBinding)?;
        let principal = installed.principal_binding();
        let binding = layout
            .principal_binding(principal.binding())
            .ok_or(Denial::UnsupportedOperation)?;
        let membership = layout
            .relation(change.directory_relation)
            .filter(|relation| relation.from == binding.principal_kind && relation.to == directory)
            .ok_or(Denial::UnsupportedOperation)?;
        let directory = B::scope_field().entity();
        let principal_index = layout
            .equality_selector_index(
                principal.principal_entity(),
                principal.principal_identity_aspect(),
                principal.principal_identity_field(),
            )
            .ok_or(Denial::UnsupportedOperation)?;
        let operation = installed.operation();
        let contracts = operation.contracts();
        let touches = contracts.touches().scopes();
        let mapping_name = principal.mapping_entity();
        let principal_name = principal.principal_entity();
        let creates = |entity| {
            touches.iter().any(
                |scope| matches!(scope, Touch::CreateEntity(target) if target.entity() == entity),
            )
        };
        let writes = |entity, locator: &AspectFieldLocator| {
            touches.iter().any(|scope| {
                matches!(scope, Touch::WriteField(target) if target.entity() == entity
                && target.contract().key() == locator.aspect().aspect_key()
                && target.field_path() == locator.field_path())
            })
        };
        let links = |relation, from, to| {
            touches.iter().any(|scope| {
                matches!(scope, Touch::LinkRelation(target)
                if target.relation() == relation && target.from() == from && target.to() == to)
            })
        };
        let reads = |relation, from, to| {
            contracts
                .graph_reads()
                .read_scopes_with_positions()
                .any(|(_, _, scope)| {
                    matches!(scope, Read::Relation(target)
                if target.relation() == relation && target.from() == from && target.to() == to)
                })
        };
        let allowed = writes(mapping_name, binding.status_locator())
            && match change.mutation {
                RegistryMutation::Onboard(_) => {
                    creates(mapping_name)
                        && creates(principal_name)
                        && writes(mapping_name, binding.identity_locator())
                        && writes(principal_name, binding.principal_identity_locator())
                        && links(principal.target_relation(), mapping_name, principal_name)
                        && links(change.directory_relation, principal_name, directory)
                }
                RegistryMutation::SetStatus(_) => {
                    reads(principal.target_relation(), mapping_name, principal_name)
                        && reads(change.directory_relation, principal_name, directory)
                }
            };
        if !allowed
            || [binding.mapping_kind, binding.principal_kind]
                .into_iter()
                .any(|kind| {
                    layout.is_signed_entity_kind(kind) || layout.signing_lifecycle.is_record(kind)
                })
        {
            return Err(Denial::UnsupportedOperation);
        }
        Ok(RegistryContract {
            binding,
            membership: membership.kind,
            principal_index,
        })
    }
}
