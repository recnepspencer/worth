//! One fact some evidence read.
use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey, LocatorAuthority,
};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::{
    AdjacencyStructuralRevisionDenial, RelationalAdjacencyDirection as Direction,
    RelationalFieldPresence,
};
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::super::view::{WorkflowAspect, WorkflowEdge, WorkflowView};
use super::super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::evidence_dependency::{
    decode_direction, WorkflowEvidenceDependencyKind as Kind,
};
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

/// One fact evidence read, and the revision it read it at.
pub(super) struct EvidenceRead {
    pub(super) entity: EntityId,
    pub(super) stamp: u64,
    pub(super) of: ReadOf,
}

pub(super) enum ReadOf {
    Entity(Option<KindId>),
    /// An aspect's revision, or whether the record has the aspect.
    Aspect(AspectKey, Option<bool>),
    Field(AspectFieldLocator),
    Adjacency(KindId, Direction),
}

/// What holds and what does not, as revisions.
const HOLDS: u64 = 1;
const FAILS: u64 = 0;

/// A revision and whether it is of something present, as one number. Zero is the
/// revision of what was never written.
const fn revision(version: u64, absent: bool) -> u64 {
    version.saturating_mul(2).saturating_add(absent as u64)
}

impl ReadOf {
    fn stamp(&self, native: Option<u64>, absent: bool) -> u64 {
        match self {
            Self::Entity(_) | Self::Aspect(_, Some(_)) => HOLDS,
            Self::Aspect(_, None) | Self::Adjacency(..) => {
                native.map_or(0, |at| revision(at, false))
            }
            Self::Field(_) => native.map_or(0, |at| revision(at, absent)),
        }
    }
}

impl EvidenceRead {
    /// The fact a dependency recorded, as the side that holds it does.
    pub(super) fn decode(
        layout: &WorthQueryWorkflowLayout,
        view: &WorkflowView<'_>,
        dependency: EntityId,
    ) -> Result<Self, Denial> {
        let fields = &layout.evidence_dependency;
        let entity = view.named(
            dependency,
            [
                &fields.entity_partition,
                &fields.entity_slot,
                &fields.entity_generation,
            ],
        )?;
        let kind = view.text(dependency, &fields.fact_kind)?;
        let aspect = || {
            let named = view.text(dependency, &fields.aspect)?;
            let aspect = named.as_deref().and_then(AspectKey::new);
            aspect.ok_or(Denial::RecordUnreadable)
        };
        let native = |locator| {
            let value = view.u64(dependency, locator)?;
            let kind = value.and_then(|value| u32::try_from(value).ok());
            kind.map(KindId::new).ok_or(Denial::RecordUnreadable)
        };
        let of = match kind.as_deref().and_then(Kind::decode) {
            Some(Kind::Entity) => ReadOf::Entity(None),
            Some(Kind::EntityKind) => ReadOf::Entity(Some(native(&fields.native_entity_kind)?)),
            Some(Kind::AspectPresent) => ReadOf::Aspect(aspect()?, Some(true)),
            Some(Kind::AspectAbsent) => ReadOf::Aspect(aspect()?, Some(false)),
            Some(Kind::AspectRevision) => ReadOf::Aspect(aspect()?, None),
            Some(Kind::FieldRevision) => {
                let field = view.text(dependency, &fields.field)?;
                let field = field.as_deref().and_then(FieldKey::new);
                ReadOf::Field(AspectFieldLocator::new(
                    LocatorAuthority::Authoritative,
                    aspect()?,
                    CanonicalFieldPath::single(field.ok_or(Denial::RecordUnreadable)?),
                ))
            }
            Some(Kind::AdjacencyRevision) => {
                let direction = view.text(dependency, &fields.direction)?;
                let direction = direction.as_deref().and_then(decode_direction);
                ReadOf::Adjacency(
                    native(&fields.relation_kind)?,
                    direction.ok_or(Denial::RecordUnreadable)?,
                )
            }
            None => return Err(Denial::RecordUnreadable),
        };
        let revision = view.u64(dependency, &fields.native_revision)?;
        let absent = view.text(dependency, &fields.field_presence)?.as_deref() == Some("absent");
        Ok(EvidenceRead {
            entity: entity.ok_or(Denial::RecordUnreadable)?,
            stamp: of.stamp(revision, absent),
            of,
        })
    }

    pub(super) fn field(&self) -> Option<&AspectFieldLocator> {
        match &self.of {
            ReadOf::Field(locator) => Some(locator),
            _ => None,
        }
    }

    pub(super) fn field_image(
        &self,
        at: &WorkflowView<'_>,
        locator: &AspectFieldLocator,
    ) -> Result<Option<Vec<u8>>, Denial> {
        Ok(at
            .field(self.entity, locator)?
            .as_ref()
            .map(canonical_aspect_value_bytes))
    }

    /// The revision one commit holds the fact at.
    pub(super) fn revision(&self, at: &WorkflowView<'_>) -> Result<u64, Denial> {
        let (view, execution) = at.projection();
        Ok(match &self.of {
            ReadOf::Entity(_) | ReadOf::Aspect(_, Some(_)) => match self.held(at)? {
                FactContent::Holds(true) => HOLDS,
                _ => FAILS,
            },
            ReadOf::Aspect(aspect, None) => {
                let read = view.read_entity_aspect_version(execution, self.entity, aspect);
                let version = read.map_err(|_| Denial::RecordUnreadable)?;
                version.flatten().map_or(0, |at| revision(at, false))
            }
            ReadOf::Field(locator) => {
                let read = view.entity_field_revision(execution, self.entity, locator);
                read.map_err(|_| Denial::RecordUnreadable)?.map_or(0, |at| {
                    let absent = at.presence() == RelationalFieldPresence::Absent;
                    revision(at.version().0, absent)
                })
            }
            ReadOf::Adjacency(kind, direction) => {
                let read = view.bounded_adjacency_structural_revision(
                    execution,
                    self.entity,
                    *kind,
                    *direction,
                    1,
                );
                match read {
                    Ok(read) => read.revision().map_or(0, |at| revision(at.0, false)),
                    Err(AdjacencyStructuralRevisionDenial::AnchorUnavailable) => 0,
                    Err(_) => return Err(Denial::RecordUnreadable),
                }
            }
        })
    }

    /// What one commit holds of the fact, whenever it was written.
    pub(super) fn held(&self, at: &WorkflowView<'_>) -> Result<FactContent, Denial> {
        Ok(match &self.of {
            ReadOf::Entity(kind) => {
                let held = at.entity(self.entity)?;
                FactContent::Holds(
                    held.is_some_and(|(held, _)| kind.is_none_or(|kind| kind == held)),
                )
            }
            ReadOf::Aspect(aspect, Some(present)) => {
                let held = at.aspect(self.entity, aspect)?.is_some();
                FactContent::Holds(held == *present && at.holds(self.entity)?)
            }
            ReadOf::Aspect(aspect, None) => FactContent::Aspect(at.aspect(self.entity, aspect)?),
            ReadOf::Field(locator) => FactContent::Field(self.field_image(at, locator)?),
            ReadOf::Adjacency(kind, direction) => {
                FactContent::Edges(at.edges(self.entity, *kind, *direction)?)
            }
        })
    }

    /// What a merge writes the fact with: the whole aspect, of a presence.
    pub(super) fn written(&self, at: &WorkflowView<'_>) -> Result<FactContent, Denial> {
        match &self.of {
            ReadOf::Aspect(aspect, Some(_)) => {
                Ok(FactContent::Aspect(at.aspect(self.entity, aspect)?))
            }
            _ => self.held(at),
        }
    }
}

/// What a commit holds of a fact, apart from the revision it was written at.
#[derive(Eq, PartialEq)]
pub(super) enum FactContent {
    Holds(bool),
    Field(Option<Vec<u8>>),
    Aspect(Option<WorkflowAspect>),
    Edges(Vec<WorkflowEdge>),
}
