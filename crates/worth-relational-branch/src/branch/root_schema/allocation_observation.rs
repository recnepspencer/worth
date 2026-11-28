//! Diagnostic retained-allocation observations, separate from before-growth quotes.
use super::*;
use worth_relational_contracts::internal_port::content::schema::RelationalContentSchemaSnapshotOwnerPort as _;
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;

impl RelationalBranchRootSchemaAuthority {
    /// The retained root owns this allocation for the duration of an inventory.
    /// Independent schema captures can reuse a logical allocation sequence.
    pub(in crate::internal_port::branch) fn physical_allocation_id(&self) -> u64 {
        self as *const Self as usize as u64
    }

    pub fn authoritative_allocation_bytes(&self) -> u64 {
        *self.allocation_bytes.get_or_init(|| {
            let registry_bytes = registry_allocation_bytes(&self.registry);
            let plan_bytes = plan_catalog_allocation_bytes(&self.aspect_plans);
            let retained_contract_bytes =
                self.retained_aspect_contracts.allocation_bytes() as usize;
            usize_to_u64(
                std::mem::size_of::<Self>()
                    .saturating_add(registry_bytes)
                    .saturating_add(plan_bytes)
                    .saturating_add(retained_contract_bytes),
            )
            .saturating_add(
                (self.relation_integrity_revisions.len() as u64)
                    .saturating_mul(std::mem::size_of::<
                        crate::schema::data::RelationIntegrityPlanRevision,
                    >() as u64),
            )
            .saturating_add(self.continuity_authority.owned_allocation_capacity_bytes())
            .saturating_add(
                SchemaAuthoritySnapshot::projection_allocation_bytes().unwrap_or(u64::MAX),
            )
        })
    }
}

fn registry_allocation_bytes(registry: &RelationalSchemaRegistry) -> usize {
    let entity_bytes = (*registry.owner_entity_kinds())
        .values()
        .fold(0_usize, |bytes, kind| {
            bytes
                .saturating_add(std::mem::size_of_val(kind))
                .saturating_add(kind.kind_name.capacity())
                .saturating_add(kind.schema_id.0.capacity())
                .saturating_add(declaration_allocation_bytes(
                    &kind.aspect_contract_declarations,
                ))
        });
    let relation_bytes =
        (*registry.owner_relation_kinds())
            .values()
            .fold(0_usize, |bytes, kind| {
                bytes
                    .saturating_add(std::mem::size_of_val(kind))
                    .saturating_add(kind.kind_name.capacity())
                    .saturating_add(kind.schema_id.0.capacity())
                    .saturating_add(declaration_allocation_bytes(
                        &kind.aspect_contract_declarations,
                    ))
            });
    std::mem::size_of::<RelationalSchemaRegistry>()
        .saturating_add(entity_bytes)
        .saturating_add(relation_bytes)
        .saturating_add((*registry.owner_content_formats()).snapshot().owned_bytes() as usize)
}

fn declaration_allocation_bytes(
    declarations: &crate::schema::data::KindAspectContractDeclarations,
) -> usize {
    declarations
        .aspects
        .iter()
        .fold(
            declarations
                .aspects
                .capacity()
                .saturating_mul(std::mem::size_of::<
                    crate::schema::data::DeclaredAspectContractBinding,
                >()),
            |bytes, declaration| {
                bytes
                    .saturating_add(declaration.binding.owned_allocation_capacity_bytes())
                    .saturating_add(declaration.contract.owned_allocation_capacity_bytes())
            },
        )
        .saturating_add(
            declarations
                .identity_declarations
                .capacity()
                .saturating_mul(std::mem::size_of::<
                    crate::schema::data::identity_declarations::IdentityBasisDeclaration,
                >()),
        )
        .saturating_add(
            declarations
                .merge_policy_declarations
                .capacity()
                .saturating_mul(std::mem::size_of::<
                    crate::schema::data::aspect_merge_policy::AspectMergePolicyDeclaration,
                >()),
        )
        .saturating_add(
            crate::schema::data::AspectExclusionGroupDeclaration::allocation_bytes(
                &declarations.exclusion_groups,
            )
            .unwrap_or(usize::MAX),
        )
}

fn plan_catalog_allocation_bytes(plans: &AspectContractPlanCatalog) -> usize {
    let bindings = plans
        .entity_plans
        .values()
        .chain(plans.relation_plans.values())
        .fold(0_usize, |bytes, plan| {
            plan.executable_bindings.iter().fold(
                bytes
                    .saturating_add(std::mem::size_of_val(plan))
                    .saturating_add(
                        crate::schema::data::AspectExclusionGroupDeclaration::allocation_bytes(
                            &plan.exclusion_groups,
                        )
                        .unwrap_or(usize::MAX),
                    )
                    .saturating_add(plan.executable_bindings.capacity().saturating_mul(
                        std::mem::size_of::<crate::schema::data::LoweredAspectContractBinding>(),
                    )),
                |bytes, binding| {
                    bytes
                        .saturating_add(binding.target.owned_allocation_capacity_bytes())
                        .saturating_add(binding.contract.owned_allocation_capacity_bytes())
                },
            )
        });
    std::mem::size_of::<AspectContractPlanCatalog>().saturating_add(bindings)
}

fn usize_to_u64(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}
