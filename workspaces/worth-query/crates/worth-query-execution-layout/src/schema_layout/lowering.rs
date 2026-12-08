//! One compiler lowers ordinary and original-Source application layouts.
use super::*;

pub fn lower_layout(
    schema: &ErasedApplicationSchemaDeclaration,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
    existing_registry: &RelationalSchemaRegistry,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
) -> Result<(WorthQueryPrimaryGraphLayout, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial>
{
    WorthQueryPrimaryGraphLayout::lower(
        schema,
        native_contracts,
        existing_registry,
        value_bindings,
        false,
    )
}

pub fn lower_layout_for_program(
    schema: &ErasedApplicationSchemaDeclaration,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
    existing_registry: &RelationalSchemaRegistry,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    current_publication_ownership: bool,
) -> Result<(WorthQueryPrimaryGraphLayout, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial>
{
    WorthQueryPrimaryGraphLayout::lower(
        schema,
        native_contracts,
        existing_registry,
        value_bindings,
        current_publication_ownership,
    )
}

pub fn lower_layout_with_original(
    schema: &ErasedApplicationSchemaDeclaration,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
    existing_registry: &RelationalSchemaRegistry,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    original: &RelationalSchemaRegistry,
    maximum_kind: Option<KindId>,
    maximum_aspect: Option<worth_foundational::facade::AspectIdentity>,
    current_publication_ownership: bool,
) -> Result<(WorthQueryPrimaryGraphLayout, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial>
{
    WorthQueryPrimaryGraphLayout::lower_with_original(
        schema,
        native_contracts,
        existing_registry,
        value_bindings,
        original,
        maximum_kind,
        maximum_aspect,
        current_publication_ownership,
    )
}

pub fn lower_layout_successor(
    schema: &ErasedApplicationSchemaDeclaration,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
    base: &RelationalSchemaRegistry,
    value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
    predecessor: &WorthQueryPrimaryGraphLayout,
    current_publication_ownership: bool,
) -> Result<(WorthQueryPrimaryGraphLayout, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial>
{
    WorthQueryPrimaryGraphLayout::lower_successor(
        schema,
        native_contracts,
        base,
        value_bindings,
        predecessor,
        current_publication_ownership,
    )
}

impl WorthQueryPrimaryGraphLayout {
    pub(crate) fn lower(
        schema: &ErasedApplicationSchemaDeclaration,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        existing_registry: &RelationalSchemaRegistry,
        value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        current_publication_ownership: bool,
    ) -> Result<(Self, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial> {
        Self::lower_with_roles(
            schema,
            native_contracts,
            existing_registry,
            value_bindings,
            None,
            source_registration::SourceRegistration::new(None),
            current_publication_ownership,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn lower_with_original(
        schema: &ErasedApplicationSchemaDeclaration,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        existing_registry: &RelationalSchemaRegistry,
        value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        original: &RelationalSchemaRegistry,
        maximum_kind: Option<KindId>,
        maximum_aspect: Option<worth_foundational::facade::AspectIdentity>,
        current_publication_ownership: bool,
    ) -> Result<(Self, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial> {
        let roles = physical_identity::PhysicalIdentityBindings::readmit(
            schema,
            native_contracts,
            value_bindings,
            original,
            maximum_kind,
            maximum_aspect,
        )?;
        let result = Self::lower_with_roles(
            schema,
            native_contracts,
            existing_registry,
            value_bindings,
            roles.as_ref(),
            source_registration::SourceRegistration::new(Some(original)),
            current_publication_ownership,
        )?;
        if let Some(roles) = &roles {
            roles.require_original(&result.1, original)?;
        }
        Ok(result)
    }

    pub(crate) fn lower_successor(
        schema: &ErasedApplicationSchemaDeclaration,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        base: &RelationalSchemaRegistry,
        value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        predecessor: &Self,
        current_publication_ownership: bool,
    ) -> Result<(Self, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial> {
        Self::lower_with_roles(
            schema,
            native_contracts,
            base,
            value_bindings,
            Some(&predecessor.physical_roles),
            source_registration::SourceRegistration::new(None),
            current_publication_ownership,
        )
    }

    // The physical-role handoff is distinct from registered occurrence retention.
    // Actual successor preparation consumes A's compiler-issued roles here with
    // genuine B declarations and a fresh B Source registration posture.
    pub(crate) fn lower_with_roles(
        schema: &ErasedApplicationSchemaDeclaration,
        native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
        existing_registry: &RelationalSchemaRegistry,
        value_bindings: &worth_query_installation::facade::WorthQueryInstalledApplicationValueBindingCatalog,
        previous_roles: Option<&physical_identity::PhysicalIdentityBindings>,
        sources: source_registration::SourceRegistration<'_>,
        current_publication_ownership: bool,
    ) -> Result<(Self, RelationalSchemaRegistry), WorthQuerySchemaLayoutDenial> {
        let mut roles = physical_identity::PhysicalIdentityAllocation::new(
            previous_roles,
            existing_registry,
            native_contracts,
        )?;
        let (entity_kinds, relation_kinds) = lower_kind_ids(schema, existing_registry, &mut roles)?;
        let (schema_id, schema_version_id) = relational_schema_basis(schema, existing_registry)?;
        let mut registry = content::lower(RelationalSchemaRegistry::new(), value_bindings)?;
        let mut aspect_contracts: BTreeMap<
            String,
            BTreeMap<AspectKey, DeclaredAspectContractBinding>,
        > = BTreeMap::new();
        let lowered_contracts =
            lower_application_contract_bindings(native_contracts, value_bindings);
        let relation_payload =
            relation_payload::ApplicationRelationPayloadLayout::lower(native_contracts, schema)?;
        let mut contracts_by_entity = lowered_contracts.by_entity;
        let mut contracts_by_relation = lowered_contracts.by_relation;

        for (entity, kind_id) in &entity_kinds {
            let declarations = contracts_by_entity.remove(entity).unwrap_or_default();
            registry = registry_lowering::register_entity_with_contracts(
                registry,
                &schema_id,
                schema_version_id,
                entity,
                *kind_id,
                declarations,
            )?;
            let registered = registry
                .entity_registration(*kind_id)
                .map_err(relational_schema_denial)?;
            let aspects = &registered.aspect_contract_declarations.aspects;
            if !aspects.is_empty() {
                aspect_contracts.insert(
                    entity.clone(),
                    aspects
                        .iter()
                        .map(|binding| (binding.aspect_key(), binding.clone()))
                        .collect(),
                );
            }
        }
        let mut fields = BTreeMap::new();
        let mut relation_layouts = BTreeMap::new();
        let mut selector_members = authorization_selectors::SelectorMembers::default();
        for member in schema.members() {
            selector_members.collect(member);
            lower_field(member, &entity_kinds, value_bindings, &mut fields)?;
            let worth_query_installation::facade::ApplicationSchemaMember::Relation {
                relation,
                from,
                to,
                integrity,
            } = member
            else {
                continue;
            };
            let layout = WorthQueryPrimaryRelationLayout {
                kind: required_kind(&relation_kinds, relation)?,
                from: required_kind(&entity_kinds, from)?,
                to: required_kind(&entity_kinds, to)?,
                source_max: integrity.cardinality.source_max,
                target_max: integrity.cardinality.target_max,
                orbit: integrity.orbit,
                recursive: integrity.recursive.clone(),
            };
            registry = register_application_relation(
                registry,
                &schema_id,
                schema_version_id,
                relation,
                layout.kind,
                layout.from,
                layout.to,
                integrity,
                &entity_kinds,
                contracts_by_relation.remove(relation).unwrap_or_default(),
            )?;
            relation_layouts.insert(relation.clone(), layout);
        }
        for locus in value_bindings.fragments().optional_record_fields() {
            let key = (
                locus.entity().to_owned(),
                locus.aspect().to_owned(),
                locus.field().to_owned(),
            );
            if let Some(field) = fields.get_mut(&key) {
                field.requires_record_write = true;
            }
        }
        let provider_kind = roles.platform_first(|| {
            next_provider_kind_id(
                existing_registry,
                entity_kinds.values().copied(),
                relation_kinds.values().copied(),
            )
        })?;
        let (registry, platform_entities) = lower_platform_entities(
            registry,
            &schema_id,
            schema_version_id,
            native_contracts.maximum_aspect_identity(),
            provider_kind,
            entity_kinds.values().copied().collect(),
            &mut roles,
            value_bindings
                .bindings()
                .any(super::provider_idempotency::is_blob_binding),
        )?;
        roles.reserve_registry(&registry);
        let principal_bindings = lower_principal_bindings(schema, &entity_kinds, &relation_kinds)?;
        let global_principal_subjects = global_principal_subject::lower(schema, &entity_kinds)?;
        let live_control_entity_kinds = live_control_roles::lower(schema, &entity_kinds)?;
        let (registry, projected_domains) = projected_member_domain::lower(
            sources,
            registry,
            schema,
            (&schema_id, schema_version_id),
            &entity_kinds,
        )?;
        let (registry, derived_relations) = derived_relation::lower(
            sources,
            registry,
            schema,
            (&schema_id, schema_version_id),
            &entity_kinds,
            &relation_kinds,
            &projected_domains,
        )?;
        let (registry, component_sets) = aggregate_identity::lower(
            registry,
            schema,
            native_contracts.maximum_aspect_identity(),
            &schema_id,
            schema_version_id,
            &entity_kinds,
            &relation_kinds,
            &mut roles,
        )?;
        let (registry, bootstrap_publication) = bootstrap_publication::lower(
            registry,
            native_contracts.maximum_aspect_identity(),
            &schema_id,
            schema_version_id,
            &mut roles,
        )?;
        let signing = signed_entities::lower(schema, &entity_kinds)?;
        let signing_lifecycle = signing_lifecycle::SigningLifecycleLayout::lower(
            schema,
            &entity_kinds,
            &relation_kinds,
        )?;
        let continuation_orderings =
            lower_continuation_orderings(schema, &entity_kinds, &relation_layouts)?;
        let owned_children =
            super::owned_children::lower_owned_children(schema, &relation_layouts)?;
        let capability_grant_joins =
            lower_capability_grant_joins(schema, &entity_kinds, &relation_layouts)?;
        let forbidden_self_grant_relations =
            super::self_grant::lower_forbidden_self_grants(schema, &relation_layouts)?;
        let (registry, managed_sources) = managed_source::lower(
            sources,
            registry,
            schema,
            (&schema_id, schema_version_id),
            &entity_kinds,
            &relation_kinds,
            &fields,
        )?;
        let authorization_selectors = selector_members.lower();
        let unique_fields = unique_fields::WorthQueryUniqueFieldNames::lower(&fields);
        let field_capabilities = field_capability_keys(fields.values());

        let (registry, persistent_names) =
            persistent_naming::lower(registry, schema, &entity_kinds, &relation_kinds)?;
        let registry = if current_publication_ownership {
            let registry = super::install_current_publication_ownership(registry)?;
            roles.reserve_registry(&registry);
            registry
        } else {
            registry
        };
        let physical_roles = roles.finish(&registry, entity_kinds, relation_kinds)?;
        Ok((
            Self {
                value_bindings: value_bindings.clone(),
                principal_bindings,
                global_principal_subjects,
                live_control_entity_kinds,
                authorization_selectors,
                physical_roles,
                relation_kinds: relation_layouts,
                incoming_sums: Default::default(),
                component_sets,
                derived_relations,
                managed_sources,
                projected_domains,
                signing,
                signing_lifecycle,
                fields,
                relation_payload,
                unique_fields,
                aspect_contracts,
                field_capabilities,
                continuation_orderings,
                owned_children,
                capability_grant_joins,
                forbidden_self_grant_relations,
                provider_idempotency: platform_entities.provider_idempotency,
                provider_dispatch_outbox: platform_entities.provider_dispatch_outbox,
                provider_inbound_completion: platform_entities.provider_inbound_completion,
                provider_aftermath_causality: platform_entities.provider_aftermath_causality,
                program_activation: platform_entities.program_activation,
                workflow: platform_entities.workflow,
                workflow_reads: None,
                bootstrap_publication,
                persistent_names,
                reachability: Default::default(),
                materializations: super::path_materializations::collect(schema.members()),
            },
            registry,
        ))
    }
}
