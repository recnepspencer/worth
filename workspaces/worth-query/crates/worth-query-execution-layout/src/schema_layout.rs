use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::{AspectContract, AspectFieldLocator, AspectKey, FieldKey};
use worth_query_installation::facade::{
    ErasedApplicationSchemaDeclaration, WorthQueryInstalledApplicationSchemaContractCatalog,
};
use worth_relational::facade::identity::KindId;
use worth_relational::facade::indexes::DerivedIndexId;
use worth_relational::facade::schema::{DeclaredAspectContractBinding, RelationalSchemaRegistry};

use crate::denial::WorthQuerySchemaLayoutDenial;

mod aggregate_identity;
mod aspect_contract;
mod content;
mod current_publication_ownership;
mod incoming_sum_indexes;
mod path_materializations;
mod reachability_indexes;
pub use aggregate_identity::{ComponentSetBinding, ComponentSetDescription};
pub use current_publication_ownership::install_current_publication_ownership;
pub use reachability_indexes::WorthQueryCompiledStepPlan;
mod application_layout_lowering;
mod authorization_selectors;
mod bootstrap_publication;
mod capability_grant_join;
mod continuation_ordering;
pub mod derived_relation;
mod entity_fields;
pub use entity_fields::WorthQueryEntityFieldLayout;
mod equality_fields;
pub mod field_coordinate;
mod field_optionality;
mod global_principal_subject;
pub use field_coordinate::InstalledFieldCoordinate;
pub use global_principal_subject::GlobalPrincipalSubjectLayout;
mod installation_primitives;
mod kind_lookup;
mod kind_owner;
pub use kind_owner::PrimaryGraphKindOwner;
mod live_control_roles;
mod managed_source;
mod member_domain;
pub use member_domain::MemberDomainBinding;
pub(crate) mod lowering;
mod native_outputs;
pub mod persistent_naming;
mod physical_identity;
mod platform_entity_lowering;
mod platform_identity_allocator;
pub mod principal_binding;
pub mod program_activation;
mod projected_member_domain;
mod provider_aftermath_causality;
mod provider_dispatch_outbox;
pub mod provider_idempotency;
pub mod provider_inbound_completion;
mod record_selection;
pub use record_selection::WorthQueryUndeclaredRecordSelection;
mod registry_lowering;
mod relation_payload;
mod self_grant;
mod signed_entities;
mod signing_lifecycle;
mod source_registration;
mod support_admission;

mod owned_children;
mod unique_fields;
mod workflow_reads;

use crate::outbox_layout::WorthQueryDispatchOutboxLayout;
use crate::workflow_schema::WorthQueryWorkflowLayout;
use application_layout_lowering::{field_capability_keys, lower_field};
use capability_grant_join::{lower_capability_grant_joins, WorthQueryCapabilityGrantJoinLayout};
use continuation_ordering::{
    lower_continuation_orderings, WorthQueryPrimaryContinuationOrderingLayout,
};
pub use installation_primitives::{
    contract_space_exhausted, invalid_member, kind_space_exhausted, planned_field_locator,
    relational_schema_denial, required_kind, valid_aspect_key, valid_field_key,
};
pub use owned_children::WorthQueryOwnedChildrenLayout;
use platform_entity_lowering::lower_platform_entities;
use principal_binding::lower_principal_bindings;
pub use principal_binding::WorthQueryPrimaryPrincipalBindingLayout;
pub use program_activation::WorthQueryProgramActivationLayout;
pub use provider_aftermath_causality::WorthQueryAftermathCausalityLayout;
pub use provider_idempotency::WorthQueryProviderIdempotencyLayout;
pub use provider_inbound_completion::WorthQueryInboundCompletionLayout;
use registry_lowering::{
    lower_application_contract_bindings, lower_kind_ids, next_provider_kind_id,
    register_application_relation, relational_schema_basis,
};
pub use registry_lowering::{register_entity, register_relation, register_relation_to_kinds};

#[derive(Debug)]
pub struct WorthQueryPrimaryGraphLayout {
    incoming_sums: incoming_sum_indexes::IncomingSumIndexes,
    value_bindings:
        worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    principal_bindings: BTreeMap<String, WorthQueryPrimaryPrincipalBindingLayout>,
    global_principal_subjects: BTreeMap<String, GlobalPrincipalSubjectLayout>,
    live_control_entity_kinds: BTreeSet<KindId>,
    authorization_selectors: authorization_selectors::WorthQueryAuthorizationSelectors,
    pub physical_roles: physical_identity::PhysicalIdentityBindings,
    relation_kinds: BTreeMap<String, WorthQueryPrimaryRelationLayout>,
    component_sets: BTreeMap<String, ComponentSetBinding>,
    derived_relations: BTreeMap<String, derived_relation::DerivedRelationLayout>,
    managed_sources: BTreeMap<String, managed_source::ManagedSource>,
    projected_domains: BTreeMap<String, projected_member_domain::ProjectedMemberDomainLayout>,
    signing: signed_entities::SignedEntityLayout,
    pub signing_lifecycle: signing_lifecycle::SigningLifecycleLayout,
    fields: BTreeMap<(String, String, String), WorthQueryPrimaryFieldLayout>,
    relation_payload: relation_payload::ApplicationRelationPayloadLayout,
    unique_fields: unique_fields::WorthQueryUniqueFieldNames,
    aspect_contracts: BTreeMap<String, BTreeMap<AspectKey, DeclaredAspectContractBinding>>,
    field_capabilities: BTreeMap<AspectKey, BTreeMap<FieldKey, bool>>,
    continuation_orderings: Vec<WorthQueryPrimaryContinuationOrderingLayout>,
    owned_children: BTreeMap<String, WorthQueryOwnedChildrenLayout>,
    capability_grant_joins: BTreeMap<(String, String), WorthQueryCapabilityGrantJoinLayout>,
    forbidden_self_grant_relations: BTreeSet<KindId>,
    provider_idempotency: WorthQueryProviderIdempotencyLayout,
    provider_dispatch_outbox: WorthQueryDispatchOutboxLayout,
    provider_inbound_completion: WorthQueryInboundCompletionLayout,
    provider_aftermath_causality: WorthQueryAftermathCausalityLayout,
    program_activation: WorthQueryProgramActivationLayout,
    workflow: WorthQueryWorkflowLayout,
    workflow_reads: Option<crate::workflow_read_indexes::WorkflowReadIndexes>,
    pub bootstrap_publication: bootstrap_publication::BootstrapPublicationLayout,
    persistent_names: Option<persistent_naming::WorthQueryPersistentNameLayout>,
    reachability: reachability_indexes::ReachabilityIndexes,
    materializations: path_materializations::PathMaterializations,
}

impl WorthQueryPrimaryGraphLayout {
    pub fn is_secret_field(&self, entity: &str, aspect: &str, field: &str) -> bool {
        self.value_bindings
            .field(entity, aspect, field)
            .is_some_and(|binding| binding.is_secret_field())
    }

    /// Whether the schema names anything persistently.
    pub fn declares_persistent_names(&self) -> bool {
        self.persistent_names
            .as_ref()
            .is_some_and(|names| !names.catalog().declares_nothing())
    }

    /// The installed persistent-name contract, absent for a schemaless world.
    pub fn persistent_names(&self) -> Option<&persistent_naming::WorthQueryPersistentNameLayout> {
        self.persistent_names.as_ref()
    }
}

#[derive(Clone, Debug)]
pub struct WorthQueryPrimaryRelationLayout {
    pub kind: KindId,
    pub from: KindId,
    pub to: KindId,
    pub source_max: Option<u64>,
    /// The declared most sources one target may have.
    pub target_max: Option<u64>,
    pub orbit: bool,
    /// The declared reachability closure over this self relation.
    pub recursive: Option<worth_query_installation::facade::ApplicationRelationRecursionRecord>,
}

#[derive(Clone, Debug)]
pub struct WorthQueryPrimaryFieldLayout {
    pub(super) projection_scope:
        std::sync::OnceLock<worth_relational::facade::runtime::ProjectionAspectScope>,
    pub record_presence: Option<AspectFieldLocator>,
    pub requires_record_write: bool,
    pub entity_kind: KindId,
    pub locator: AspectFieldLocator,
    /// Whether the schema declares the field equality-queryable.
    pub equality_queryable: bool,
    pub(super) signed_aggregate: bool,
    /// The installed equality index; `None` until installation registers it.
    pub equality_index_id: Option<DerivedIndexId>,
    pub unique: bool,
}

impl WorthQueryPrimaryFieldLayout {
    /// Immutable scope for this field. The same layout serves every canonical
    /// read of the field with no per-read scope construction.
    pub fn projection_scope(&self) -> &worth_relational::facade::runtime::ProjectionAspectScope {
        self.projection_scope.get_or_init(|| {
            worth_relational::facade::runtime::ProjectionAspectScope::fields(
                self.locator.aspect().aspect_key().clone(),
                self.locator.field_path().fields().iter().cloned(),
            )
        })
    }
}

impl WorthQueryPrimaryGraphLayout {
    pub fn relation(&self, relation: &str) -> Option<&WorthQueryPrimaryRelationLayout> {
        self.relation_kinds.get(relation)
    }

    pub fn application_entity_kind_without_create_scope(
        &self,
        touches: &worth_query_installation::facade::WorthQueryOperationTouchContract,
    ) -> Option<KindId> {
        self.physical_roles.entities
            .iter()
            .find(|(entity, _)| {
                !touches.scopes().iter().any(|scope| matches!(
                    scope,
                    worth_query_installation::facade::WorthQueryOperationTouchScope::CreateEntity(scope)
                        if scope.entity() == *entity
                ))
            })
            .map(|(_, kind)| *kind)
    }

    pub fn field_locator(
        &self,
        entity: &str,
        aspect: &str,
        field: &str,
    ) -> Option<&AspectFieldLocator> {
        self.fields
            .get(&(entity.to_string(), aspect.to_string(), field.to_string()))
            .map(|layout| &layout.locator)
    }

    pub const fn provider_idempotency(&self) -> &WorthQueryProviderIdempotencyLayout {
        &self.provider_idempotency
    }

    pub fn provider_idempotency_mut(&mut self) -> &mut WorthQueryProviderIdempotencyLayout {
        &mut self.provider_idempotency
    }

    pub const fn provider_dispatch_outbox(&self) -> &WorthQueryDispatchOutboxLayout {
        &self.provider_dispatch_outbox
    }

    pub const fn provider_inbound_completion(&self) -> &WorthQueryInboundCompletionLayout {
        &self.provider_inbound_completion
    }

    pub const fn provider_aftermath_causality(&self) -> &WorthQueryAftermathCausalityLayout {
        &self.provider_aftermath_causality
    }

    pub fn provider_aftermath_causality_mut(&mut self) -> &mut WorthQueryAftermathCausalityLayout {
        &mut self.provider_aftermath_causality
    }

    pub const fn program_activation(&self) -> &WorthQueryProgramActivationLayout {
        &self.program_activation
    }

    pub const fn workflow(&self) -> &WorthQueryWorkflowLayout {
        &self.workflow
    }

    pub fn workflow_mut(&mut self) -> &mut WorthQueryWorkflowLayout {
        &mut self.workflow
    }

    /// Owner-admitted internal metadata kinds that Home readmission may scan on
    /// a recovered branch while generated application records are suspended.
    /// Never includes any application entity or relation kind.
    pub fn home_readmission_metadata_kinds(
        &self,
    ) -> worth_relational::facade::runtime::HomeReadmissionMetadataKinds {
        let (workflow_entities, workflow_relations) = self.workflow.home_readmission_kinds();
        let entity_kinds = [
            self.bootstrap_publication.kind,
            self.program_activation.entity_kind,
            self.provider_idempotency.entity_kind,
            self.provider_dispatch_outbox.entity_kind,
            self.provider_inbound_completion.kind,
            self.provider_aftermath_causality.entity_kind,
        ]
        .into_iter()
        .chain(workflow_entities);
        worth_relational::facade::runtime::HomeReadmissionMetadataKinds::new(
            entity_kinds,
            workflow_relations,
        )
    }
}

mod court_doors_for_test;
