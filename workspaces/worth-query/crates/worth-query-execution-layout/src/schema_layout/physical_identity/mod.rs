//! Compiler-issued physical roles are DATA, independent of Source issuers.
use super::*;
use worth_foundational::facade::{AggregateDefinitionIdentity, AspectIdentity};
use worth_relational::facade::schema::{AggregateIdentityStorage, SchemaAuthoritySnapshot};
mod allocation;
mod predecessor;
mod registration_mismatch;
mod source_application;
pub(super) use allocation::PhysicalIdentityAllocation;
pub(super) use predecessor::private_entity_role;

#[derive(Debug, Clone)]
pub struct PhysicalIdentityBindings {
    pub(super) entities: BTreeMap<String, KindId>,
    pub(super) relations: BTreeMap<String, KindId>,
    pub(super) entity_ids: BTreeSet<KindId>,
    pub(super) relation_ids: BTreeSet<KindId>,
    platform_first: KindId,
    platform_aspects: [AspectIdentity; 18],
    aggregate_storage: Option<AggregateIdentityStorage>,
    memberships: BTreeMap<AggregateDefinitionIdentity, KindId>,
    /// Native's current-publication ownership records, which only a producer's
    /// own publication writes.
    current_publication: BTreeSet<KindId>,
    bootstrap: (KindId, AspectIdentity),
    maximum_kind: Option<KindId>,
    maximum_aspect: Option<AspectIdentity>,
}
impl PhysicalIdentityBindings {
    pub(super) fn from_compiled(
        registry: &RelationalSchemaRegistry,
        entities: BTreeMap<String, KindId>,
        relations: BTreeMap<String, KindId>,
        maximum_kind: Option<KindId>,
        maximum_aspect: Option<AspectIdentity>,
    ) -> Result<Self, WorthQuerySchemaLayoutDenial> {
        let snapshot = registry.authority_snapshot();
        Self::from_snapshot(
            registry,
            &snapshot,
            entities,
            relations,
            maximum_kind,
            maximum_aspect,
        )
    }
    fn from_snapshot(
        registry: &RelationalSchemaRegistry,
        snapshot: &SchemaAuthoritySnapshot,
        entities: BTreeMap<String, KindId>,
        relations: BTreeMap<String, KindId>,
        maximum_kind: Option<KindId>,
        maximum_aspect: Option<AspectIdentity>,
    ) -> Result<Self, WorthQuerySchemaLayoutDenial> {
        let entity_ids = entities.values().copied().collect();
        let relation_ids = relations.values().copied().collect();
        let (platform_first, platform_aspects) =
            super::platform_identity_allocator::readmit_roles(registry, snapshot, &entity_ids)?;
        let (aggregate_storage, memberships) =
            super::aggregate_identity::readmit_physical_roles(registry, snapshot)?;
        let bootstrap =
            super::bootstrap_publication::readmit_role(registry, snapshot, &entity_ids)?;
        let current_publication = current_publication_kinds(registry, snapshot);
        let mut result = Self {
            entities,
            relations,
            entity_ids,
            relation_ids,
            platform_first,
            platform_aspects,
            aggregate_storage,
            memberships,
            current_publication,
            bootstrap,
            maximum_kind,
            maximum_aspect,
        };
        result.reserve_snapshot(registry, snapshot);
        Ok(result)
    }
    fn reserve_snapshot(
        &mut self,
        registry: &RelationalSchemaRegistry,
        snapshot: &SchemaAuthoritySnapshot,
    ) {
        for kind in &snapshot.entity_kinds {
            self.maximum_kind = self.maximum_kind.max(Some(kind.kind_id));
            let entry = registry
                .entity_registration(kind.kind_id)
                .expect("snapshot entry");
            for aspect in &entry.aspect_contract_declarations.aspects {
                self.maximum_aspect = self.maximum_aspect.max(Some(aspect.contract.identity()));
            }
        }
        for kind in &snapshot.relation_kinds {
            self.maximum_kind = self.maximum_kind.max(Some(kind.kind_id));
            let entry = registry
                .relation_registration(kind.kind_id)
                .expect("snapshot entry");
            for aspect in &entry.aspect_contract_declarations.aspects {
                self.maximum_aspect = self.maximum_aspect.max(Some(aspect.contract.identity()));
            }
        }
    }
    /// Whether commit finalization, not a caller, writes this entity kind.
    pub(super) fn recomputes_entity_kind(&self, kind: KindId) -> bool {
        self.aggregate_storage
            .is_some_and(|storage| storage.aggregate_kind == kind)
            || self.current_publication.contains(&kind)
    }
    /// Whether commit finalization, not a caller, writes this relation kind.
    pub(super) fn recomputes_relation_kind(&self, kind: KindId) -> bool {
        self.aggregate_storage
            .is_some_and(|storage| storage.lineage_kind == kind)
            || self
                .memberships
                .values()
                .any(|membership| *membership == kind)
            || self.current_publication.contains(&kind)
    }
    fn platform_identity(&self, identity: AspectIdentity) -> bool {
        self.platform_aspects.contains(&identity)
            || identity == self.bootstrap.1
            || self.aggregate_storage.is_some_and(|storage| {
                identity == storage.aggregate_aspect
                    || identity == storage.lineage_aspect
                    || storage.projected.is_some_and(|projected| {
                        identity == projected.coordinate_aspect
                            || identity == projected.membership_aspect
                    })
            })
    }
    pub(super) fn require_authored_identities(
        &self,
        identities: impl Iterator<Item = AspectIdentity>,
    ) -> Result<(), WorthQuerySchemaLayoutDenial> {
        if identities
            .into_iter()
            .any(|identity| self.platform_identity(identity))
        {
            return Err(invalid_member(
                "authored aspect identity collides with a retained platform role",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod naming_tests;
#[cfg(test)]
mod predecessor_mismatches;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod value_layout;

/// Every kind of the current-publication storage a producer of the registry
/// installed. A producer's settlement writes them; no caller does.
fn current_publication_kinds(
    registry: &RelationalSchemaRegistry,
    snapshot: &SchemaAuthoritySnapshot,
) -> BTreeSet<KindId> {
    let storage = (snapshot.relation_kinds.iter()).find_map(|kind| {
        let entry = registry.relation_registration(kind.kind_id).ok()?;
        entry.relation_integrity.current_publication_storage.clone()
    });
    let Some(storage) = storage else {
        return BTreeSet::new();
    };
    let links = [
        storage.position_link,
        storage.publication_link,
        storage.member_link,
        storage.edge_link,
        storage.scope_link,
        storage.input_link,
    ];
    let records = [
        storage.catalog_kind,
        storage.publication_kind,
        storage.edge_kind,
        storage.position_kind,
    ];
    records.into_iter().chain(links).collect()
}
