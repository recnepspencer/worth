//! Projected identity traits do not impose traits on schema and entity markers.
use std::{cmp::Ordering, marker::PhantomData, sync::Arc};

use worth_relational::facade::{
    identity::{EntityId, KindId},
    runtime::RelationalAppliedCandidateReadQualification,
};

mod identity_encoding;

/// An entity observed by an invariant projection, typed by its entity kind.
/// Its authority identifies the exact projection that observed it.
pub struct WorthQueryInvariantEntityIdentity<Schema, Entity> {
    pub(crate) entity_id: EntityId,
    pub(crate) kind: KindId,
    pub(crate) entity: Arc<str>,
    pub(crate) authority_identity: u64,
    pub(crate) phase:
        Option<worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification>,
    pub(crate) _marker: PhantomData<fn() -> (Schema, Entity)>,
}

impl<S, E> Clone for WorthQueryInvariantEntityIdentity<S, E> {
    fn clone(&self) -> Self {
        Self {
            entity_id: self.entity_id,
            kind: self.kind,
            entity: Arc::clone(&self.entity),
            authority_identity: self.authority_identity,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}
impl<S, E> std::fmt::Debug for WorthQueryInvariantEntityIdentity<S, E> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorthQueryInvariantEntityIdentity")
            .field("entity_id", &self.entity_id)
            .field("kind", &self.kind)
            .field("entity", &self.entity)
            .field("authority_identity", &self.authority_identity)
            .field("phase", &self.phase)
            .field("_marker", &self._marker)
            .finish()
    }
}

#[derive(Clone, Copy)]
pub struct NativeIdentity<'a> {
    pub entity: &'a Arc<str>,
    pub entity_id: EntityId,
    pub kind: KindId,
    pub authority: u64,
    pub phase: Option<RelationalAppliedCandidateReadQualification>,
}
impl<S, E> WorthQueryInvariantEntityIdentity<S, E> {
    pub const fn entity_id(&self) -> EntityId {
        self.entity_id
    }

    pub fn kind(&self) -> KindId {
        self.kind
    }

    pub fn entity(&self) -> &Arc<str> {
        &self.entity
    }

    pub fn authority_identity(&self) -> u64 {
        self.authority_identity
    }

    pub fn phase(
        &self,
    ) -> Option<worth_relational::facade::runtime::RelationalAppliedCandidateReadQualification>
    {
        self.phase
    }
}

impl<S, E> WorthQueryInvariantEntityIdentity<S, E> {
    #[inline(always)]
    pub fn native_identity(&self) -> NativeIdentity<'_> {
        NativeIdentity {
            entity: &self.entity,
            entity_id: self.entity_id,
            kind: self.kind,
            authority: self.authority_identity,
            phase: self.phase,
        }
    }
}
impl WorthQueryInvariantEntityIdentity<(), ()> {
    #[inline(always)]
    pub fn into_typed<S, E>(self) -> WorthQueryInvariantEntityIdentity<S, E> {
        WorthQueryInvariantEntityIdentity {
            entity_id: self.entity_id,
            kind: self.kind,
            entity: self.entity,
            authority_identity: self.authority_identity,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}
impl NativeIdentity<'_> {
    pub fn local_to(
        self,
        authority: u64,
        phase: Option<RelationalAppliedCandidateReadQualification>,
        entity: &str,
    ) -> bool {
        self.authority == authority
            && self.entity.as_ref() == entity
            && self
                .phase
                .is_none_or(|identity_phase| Some(identity_phase) == phase)
    }
    pub(crate) fn owned(self) -> WorthQueryInvariantEntityIdentity<(), ()> {
        WorthQueryInvariantEntityIdentity {
            entity_id: self.entity_id,
            kind: self.kind,
            entity: Arc::clone(self.entity),
            authority_identity: self.authority,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}

impl<S, E> WorthQueryInvariantEntityIdentity<S, E> {
    pub fn fragment_schema<Schema>(&self) -> WorthQueryInvariantEntityIdentity<Schema, ()> {
        WorthQueryInvariantEntityIdentity {
            entity_id: self.entity_id,
            kind: self.kind,
            entity: Arc::clone(&self.entity),
            authority_identity: self.authority_identity,
            phase: self.phase,
            _marker: PhantomData,
        }
    }
}

impl<Schema, Entity> WorthQueryInvariantEntityIdentity<Schema, Entity> {
    pub fn entity_name(&self) -> &str {
        &self.entity
    }
}

impl<Schema, Entity> PartialEq for WorthQueryInvariantEntityIdentity<Schema, Entity> {
    fn eq(&self, other: &Self) -> bool {
        self.authority_identity == other.authority_identity
            && self.entity_id == other.entity_id
            && self.kind == other.kind
            && self.entity == other.entity
    }
}

impl<Schema, Entity> Eq for WorthQueryInvariantEntityIdentity<Schema, Entity> {}

impl<Schema, Entity> PartialOrd for WorthQueryInvariantEntityIdentity<Schema, Entity> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<Schema, Entity> Ord for WorthQueryInvariantEntityIdentity<Schema, Entity> {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            self.authority_identity,
            self.entity_id,
            self.kind,
            self.entity.as_ref(),
        )
            .cmp(&(
                other.authority_identity,
                other.entity_id,
                other.kind,
                other.entity.as_ref(),
            ))
    }
}

/// An entity identity encodes exactly what its equality compares: the
/// installation's projection authority, the entity, its kind and its entity
/// name. Two identities from one installation encode alike exactly when they
/// are equal; an identity issued by another installation never matches.
impl<Schema, Entity> serde::Serialize for WorthQueryInvariantEntityIdentity<Schema, Entity> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut identity = serializer.serialize_struct("WorthQueryInvariantEntityIdentity", 4)?;
        identity.serialize_field(
            "authority_identity",
            &identity_encoding::ProjectionAuthorityEncoding(self.authority_identity),
        )?;
        identity.serialize_field("entity_id", &self.entity_id)?;
        identity.serialize_field("kind", &self.kind)?;
        identity.serialize_field("entity", self.entity.as_ref())?;
        identity.end()
    }
}
