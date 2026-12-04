//! Read-only selectors share one exact projection snapshot and installed domain.

/// Issue a complete cohort in the Native iterator's canonical order.
/// The caller opens the result allocation and supplies its own admission.
pub fn materialize_cohort<Key, Member, Denial>(
    mut members: Vec<Member>,
    keys: impl IntoIterator<Item = Key>,
    mut issue: impl FnMut(Key) -> Result<Member, Denial>,
) -> Result<Vec<Member>, Denial> {
    for key in keys {
        members.push(issue(key)?);
    }
    Ok(members)
}
use crate::domain_computation::primary_graph::{
    schema_layout::MemberDomainBinding as Domain, source_facts::SourceFactsAllocation,
};
use crate::projection_traversal_denial::WorthQueryInvariantProjectionTraversalDenial as Denial;
use std::{marker::PhantomData, sync::Arc};
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    runtime::PinnedDerivedRelationRead, schema::NativeMemberKey as Key,
};
use {
    super::{
        WorthQueryApplicationInvariantProjectionReader as Reader,
        WorthQueryInvariantEntityIdentity as Entity,
    },
    crate::projection_traversal_denial::WorthQueryInvariantProjectionTraversalDenialKind as Kind,
};

/// A local read-only graph member; a projected case cannot become an Entity target.
pub struct WorthQueryInvariantGraphMember<S, M> {
    pub(crate) key: Key,
    domain: Domain,
    entity: Option<Entity<S, M>>,
    pub(crate) carrier_name: Arc<str>,
    origin: super::super::projection_read_origin::ProjectionReadOrigin,
    cookie: u64,
    _source: Option<MemberSource>,
    _allocation: Option<Arc<SourceFactsAllocation>>,
}

#[derive(Clone)]
enum MemberSource {
    Derived {
        _read: Arc<PinnedDerivedRelationRead>,
    },
    Aggregate {
        _read: Arc<
            crate::domain_computation::primary_graph::aggregate_observation::AggregateObservation<
                Key,
            >,
        >,
    },
}

impl<S, M> crate::ports::InvariantGraphMemberInternalPort for WorthQueryInvariantGraphMember<S, M> {
    fn key(&self) -> &Key {
        &self.key
    }

    fn carrier_name(&self) -> &Arc<str> {
        &self.carrier_name
    }
}

impl<S: ApplicationSchema, M> crate::ports::InvariantGraphMemberOpsInternalPort<S, M>
    for WorthQueryInvariantGraphMember<S, M>
{
    fn check(&self, reader: &Reader<'_, S>, domain: &Domain) -> Result<(), Denial> {
        Self::check(self, reader, domain)
    }

    fn from_entity(reader: &Reader<'_, S>, entity: &Entity<S, M>) -> Result<Self, Denial> {
        Self::from_entity(reader, entity)
    }

    fn from_source(
        reader: &mut Reader<'_, S>,
        key: &Key,
        domain: &Domain,
        source: &Arc<PinnedDerivedRelationRead>,
        allocation: Option<&Arc<SourceFactsAllocation>>,
    ) -> Result<Self, Denial> {
        Self::from_source(reader, key, domain, source, allocation)
    }
}
impl<S, M> Clone for WorthQueryInvariantGraphMember<S, M> {
    fn clone(&self) -> Self {
        Self {
            key: self.key.clone(),
            domain: self.domain.clone(),
            entity: self.entity.as_ref().map(clone_entity),
            carrier_name: self.carrier_name.clone(),
            origin: self.origin.clone(),
            cookie: self.cookie,
            _source: self._source.clone(),
            _allocation: self._allocation.clone(),
        }
    }
}
impl<S, M> WorthQueryInvariantGraphMember<S, M> {
    pub fn as_entity(&self) -> Option<&Entity<S, M>> {
        self.entity.as_ref()
    }
    pub fn carrier_id(&self) -> worth_relational::facade::identity::EntityId {
        self.key.carrier()
    }
    pub fn case(&self) -> Option<&str> {
        match &self.key {
            Key::Entity(_) => None,
            Key::Projected(member) => Some(&member.case),
        }
    }
}
impl<
        S: ApplicationSchema,
        D: worth_query_declaration::facade::application_schema::ApplicationProjectedDomain<S>,
    > WorthQueryInvariantGraphMember<S, D>
{
    pub fn case_of(&self) -> Option<D::Case> {
        use worth_query_declaration::facade::application_schema::FiniteCase;
        let Key::Projected(member) = &self.key else {
            return None;
        };
        if member.domain.name != D::reference().name() {
            return None;
        }
        D::Case::from_identifier(&member.case)
    }
}
impl<S: ApplicationSchema, M> WorthQueryInvariantGraphMember<S, M> {
    pub(crate) fn check(&self, reader: &Reader<'_, S>, domain: &Domain) -> Result<(), Denial> {
        if self.cookie != reader.authority_identity
            || self.origin != reader.native.origin(reader.snapshot)
            || &self.domain != domain
        {
            return Err(Denial::new(
                Kind::ForeignIdentity,
                self.carrier_name.as_ref(),
            ));
        }
        Ok(())
    }
    pub(crate) fn from_entity(
        reader: &Reader<'_, S>,
        entity: &Entity<S, M>,
    ) -> Result<Self, Denial> {
        if !reader.identity_is_local(entity, &entity.entity)
            || reader.layout.entity_kind(&entity.entity) != Some(entity.kind)
        {
            return Err(Denial::new(Kind::ForeignIdentity, entity.entity.as_ref()));
        }
        Ok(Self {
            key: entity.entity_id.into(),
            domain: Domain::Entity(entity.kind),
            entity: Some(clone_entity(entity)),
            carrier_name: entity.entity.clone(),
            origin: reader.native.origin(reader.snapshot).retained(),
            cookie: reader.authority_identity,
            _source: None,
            _allocation: None,
        })
    }
    pub(crate) fn from_source(
        reader: &mut Reader<'_, S>,
        key: &Key,
        domain: &Domain,
        source: &Arc<PinnedDerivedRelationRead>,
        allocation: Option<&Arc<SourceFactsAllocation>>,
    ) -> Result<Self, Denial> {
        Self::from_observation(
            reader,
            key,
            domain,
            MemberSource::Derived {
                _read: source.clone(),
            },
            allocation,
        )
    }

    pub(crate) fn from_aggregate(
        reader: &mut Reader<'_, S>,
        key: &Key,
        domain: &Domain,
        source: &Arc<
            crate::domain_computation::primary_graph::aggregate_observation::AggregateObservation<
                Key,
            >,
        >,
        allocation: &Arc<SourceFactsAllocation>,
    ) -> Result<Self, Denial> {
        Self::from_observation(
            reader,
            key,
            domain,
            MemberSource::Aggregate {
                _read: source.clone(),
            },
            Some(allocation),
        )
    }

    fn from_observation(
        reader: &mut Reader<'_, S>,
        key: &Key,
        domain: &Domain,
        source: MemberSource,
        allocation: Option<&Arc<SourceFactsAllocation>>,
    ) -> Result<Self, Denial> {
        let kind = match domain {
            Domain::Entity(kind) => *kind,
            Domain::Projected(domain) => domain.parts().carrier,
        };
        let name = reader
            .layout
            .entity_name(kind)
            .ok_or_else(|| Denial::new(Kind::EndpointUnavailable, "derived carrier"))?;
        if let Some(allocation) = allocation {
            let bytes = worth_foundational::allocation_layout::arc_str_bytes(name.len())
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or_else(|| reader.walk_stop(worth_relational::facade::transactions::RelationalExecutionDenialCause::ChargedBytesOverflow, "derived carrier"))?;
            allocation
                .claim(reader.execution, bytes)
                .map_err(|cause| reader.walk_stop(cause, "derived carrier"))?;
        }
        let name: Arc<str> = Arc::from(
            reader
                .layout
                .entity_name(kind)
                .expect("checked installed carrier"),
        );
        let entity = match (key, domain) {
            (Key::Entity(id), Domain::Entity(kind)) => Some(Entity {
                entity_id: *id,
                kind: *kind,
                entity: name.clone(),
                authority_identity: reader.authority_identity,
                phase: reader
                    .native
                    .candidate_identity()
                    .map(|id| id.qualification()),
                _marker: PhantomData,
            }),
            (Key::Projected(_), Domain::Projected(_)) => None,
            _ => return Err(Denial::new(Kind::ForeignIdentity, name.as_ref())),
        };
        Ok(Self {
            key: key.clone(),
            domain: domain.clone(),
            entity,
            carrier_name: name,
            origin: reader.native.origin(reader.snapshot).retained(),
            cookie: reader.authority_identity,
            _source: Some(source),
            _allocation: allocation.cloned(),
        })
    }
}
fn clone_entity<S, M>(entity: &Entity<S, M>) -> Entity<S, M> {
    Entity {
        entity_id: entity.entity_id,
        kind: entity.kind,
        entity: entity.entity.clone(),
        authority_identity: entity.authority_identity,
        phase: entity.phase,
        _marker: PhantomData,
    }
}
