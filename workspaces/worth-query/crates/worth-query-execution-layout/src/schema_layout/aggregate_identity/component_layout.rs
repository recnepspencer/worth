//! Retained component metadata comes from the same installed Native declaration.
use super::*;
use std::sync::Arc;
use worth_relational::facade::schema::RelationIntegrityPlanRevision;

#[derive(Clone, Debug)]
pub struct ComponentSetBinding {
    description: ComponentSetDescription,
    native_revision: RelationIntegrityPlanRevision,
}

#[derive(Clone, Debug)]
pub struct ComponentSetDescription {
    pub member: Arc<str>,
    pub member_domain: worth_relational::facade::schema::NativeMemberDomain,
    pub source: Option<worth_relational::facade::schema::DerivedRelationHandle>,
    pub carriers: Arc<[(Arc<str>, KindId)]>,
    pub member_kind: KindId,
    pub membership_kind: KindId,
    pub definition: AggregateDefinitionIdentity,
    pub sources: Arc<[(Arc<str>, KindId)]>,
}

impl std::ops::Deref for ComponentSetBinding {
    type Target = ComponentSetDescription;

    fn deref(&self) -> &Self::Target {
        &self.description
    }
}

pub(super) fn retain(
    definition: &definitions::Definition<'_>,
    member_kind: KindId,
    membership_kind: KindId,
    registry: &RelationalSchemaRegistry,
    entities: &BTreeMap<String, KindId>,
    relations: &BTreeMap<String, KindId>,
) -> Result<Option<(String, ComponentSetBinding)>, WorthQuerySchemaLayoutDenial> {
    let Some(meaning) = definition.component.as_ref() else {
        return Ok(None);
    };
    let mut carriers = BTreeMap::new();
    let sources = match meaning {
        definitions::ComponentMeaning::Stored(meaning) => meaning
            .relations()
            .iter()
            .zip(
                definition
                    .source
                    .stored_relations()
                    .expect("stored definition"),
            )
            .map(|(name, kind)| (Arc::from(name.as_str()), *kind))
            .collect(),
        definitions::ComponentMeaning::Derived(_) => {
            let handle = definition
                .native_source
                .as_ref()
                .expect("derived definition");
            let relation_names: BTreeMap<_, _> =
                relations.iter().map(|(name, kind)| (*kind, name)).collect();
            let entity_names: BTreeMap<_, _> =
                entities.iter().map(|(name, kind)| (*kind, name)).collect();
            for domain in handle.projected_domains() {
                let actual = registry
                    .projected_member_domain(domain)
                    .ok_or_else(|| super::super::invalid_member(&domain.name))?;
                let name = entity_names
                    .get(&actual.parts().carrier)
                    .ok_or_else(|| super::super::invalid_member(&domain.name))?;
                carriers.insert(Arc::from(name.as_str()), actual.parts().carrier);
            }
            handle
                .physical_sources()
                .iter()
                .map(|(kind, _, _)| {
                    Ok((
                        Arc::from(
                            relation_names
                                .get(kind)
                                .ok_or_else(|| super::super::invalid_member(meaning.name()))?
                                .as_str(),
                        ),
                        *kind,
                    ))
                })
                .collect::<Result<Arc<[_]>, WorthQuerySchemaLayoutDenial>>()?
        }
    };
    let member_domain = definition
        .native_source
        .as_ref()
        .map(|source| source.parts().from.clone())
        .unwrap_or(worth_relational::facade::schema::NativeMemberDomain::Entity(member_kind));
    Ok(Some((
        meaning.name().to_owned(),
        ComponentSetBinding::bind(
            registry,
            ComponentSetDescription {
                member: Arc::from(definition.member.name()),
                member_domain,
                source: definition.native_source.clone(),
                carriers: carriers.into_iter().collect(),
                member_kind,
                membership_kind,
                definition: definition.identity,
                sources,
            },
        )
        .ok_or_else(|| super::super::invalid_member(meaning.name()))?,
    )))
}

impl ComponentSetBinding {
    /// Verify the member and source roster once, against the registered contract.
    pub fn bind(
        registry: &RelationalSchemaRegistry,
        description: ComponentSetDescription,
    ) -> Option<Self> {
        let registration = registry
            .relation_registration(description.membership_kind)
            .ok()?;
        let integrity = &registration.relation_integrity;
        let contract = integrity.aggregate_identity.as_ref()?;
        if contract.definition != description.definition
            || contract.member_kind != description.member_kind
            || contract.membership_kind != description.membership_kind
        {
            return None;
        }
        use worth_relational::facade::schema::NativeMemberDomain;
        let (name, kind) = match &description.member_domain {
            NativeMemberDomain::Entity(kind) => (
                registry.entity_registration(*kind).ok()?.kind_name.as_str(),
                *kind,
            ),
            NativeMemberDomain::Projected { projected } => (
                projected.name.as_str(),
                registry.projected_member_domain(projected)?.parts().carrier,
            ),
        };
        if name != description.member.as_ref() || kind != description.member_kind {
            return None;
        }
        let mut source_kinds = Vec::with_capacity(description.sources.len());
        for (name, kind) in &*description.sources {
            if registry.relation_registration(*kind).ok()?.kind_name != name.as_ref() {
                return None;
            }
            source_kinds.push(*kind);
        }
        source_kinds.sort_unstable();
        let matches = match (&contract.source, &description.source) {
            (AggregateIdentitySource::Components { relations }, None) => {
                *relations == source_kinds
                    && description.carriers.is_empty()
                    && matches!(description.member_domain, NativeMemberDomain::Entity(_))
            }
            (AggregateIdentitySource::DerivedComponents { derived_components }, Some(source)) => {
                let actual = registry.derived_relation(derived_components)?;
                let installed_sources: Vec<_> = actual
                    .physical_sources()
                    .iter()
                    .map(|(kind, _, _)| *kind)
                    .collect();
                let installed_carriers = actual
                    .projected_domains()
                    .iter()
                    .map(|domain| {
                        let kind = registry.projected_member_domain(domain)?.parts().carrier;
                        let name = registry.entity_registration(kind).ok()?.kind_name.as_str();
                        Some((name, kind))
                    })
                    .collect::<Option<std::collections::BTreeSet<_>>>()?;
                let declared_carriers: std::collections::BTreeSet<_> = description
                    .carriers
                    .iter()
                    .map(|(name, kind)| (name.as_ref(), *kind))
                    .collect();
                actual == *source
                    && actual.parts().from == description.member_domain
                    && actual.parts().to == description.member_domain
                    && installed_sources == source_kinds
                    && installed_carriers == declared_carriers
                    && declared_carriers.len() == description.carriers.len()
            }
            _ => false,
        };
        matches.then_some(Self {
            description,
            native_revision: integrity.plan_revision,
        })
    }

    /// Check the retained binding against the selected snapshot's native schema.
    /// The revision already commits to the native coupling roster.
    pub fn admits_schema(&self, registry: &RelationalSchemaRegistry) -> bool {
        let Ok(registration) = registry.relation_registration(self.membership_kind) else {
            return false;
        };
        registration.relation_integrity.plan_revision == self.native_revision
            && self.source.as_ref().is_none_or(|source| {
                registry.derived_relation(&source.parts().identity).as_ref() == Some(source)
            })
    }
}

impl super::super::WorthQueryPrimaryGraphLayout {
    pub fn component_set(&self, name: &str) -> Option<&ComponentSetBinding> {
        self.component_sets.get(name)
    }
}
