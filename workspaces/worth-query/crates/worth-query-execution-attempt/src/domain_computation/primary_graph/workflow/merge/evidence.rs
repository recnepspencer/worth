//! Whether what an instance's evidence rests on stands after a merge.
use std::collections::BTreeMap;

use worth_foundational::facade::{
    AspectFieldLocator, AspectKey, CanonicalFieldPath, FieldKey, LocatorAuthority,
};
use worth_merge_algebra::workflow::{evidence_stale, EvidenceSides};
use worth_relational::facade::identity::{EntityId, KindId};
use worth_relational::facade::runtime::{
    AdjacencyStructuralRevisionDenial, RelationalAdjacencyDirection as Direction,
    RelationalFieldPresence,
};

use super::instance::{WorkflowInstances, WorkflowTransitionFacts};
use super::view::WorkflowView;
use super::WorkflowMergeDenial as Denial;
use crate::domain_computation::primary_graph::workflow::evidence_dependency::{
    decode_direction, WorkflowEvidenceDependencyKind as Kind,
};
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

/// What some evidence read, which is no longer as it was read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowStaleEvidence {
    pub instance: EntityId,
    pub read: EntityId,
    /// Absent where the evidence rests on the record or its relations.
    pub field: Option<AspectFieldLocator>,
}

/// The side that holds an instance, the other one, and what both came from.
pub(super) struct EvidenceMerge<'s, 'a> {
    pub(super) layout: &'s WorthQueryWorkflowLayout,
    pub(super) holder: &'s WorkflowView<'a>,
    pub(super) other: &'s WorkflowView<'a>,
    pub(super) bases: &'s [WorkflowView<'a>],
    /// The merge brings the instance to the target.
    pub(super) carried: bool,
}

/// What a transition's evidence is still for.
enum Use {
    /// Nothing: a later run of its node replaced it, or every approval of it ran.
    Spent,
    Collected,
    Approved(Vec<EntityId>),
}

impl EvidenceMerge<'_, '_> {
    /// The first evidence of a live instance that does not stand, if any.
    ///
    /// Complexity: O(the instance's transitions, and what its evidence read).
    pub(super) fn stale(
        &self,
        instance: EntityId,
    ) -> Result<Option<WorkflowStaleEvidence>, Denial> {
        let held = WorkflowInstances {
            layout: self.layout,
            view: self.holder,
        };
        if !held.live(instance)? {
            return Ok(None);
        }
        let transitions = held.transitions(instance)?;
        let latest = latest_of_each_node(&transitions);
        for transition in latest.values() {
            let Some(evidence) = transition.evidence else {
                continue;
            };
            let approvals = match self.usage(evidence, &transitions, &latest)? {
                Use::Spent => continue,
                Use::Collected => Vec::new(),
                Use::Approved(approvals) => approvals,
            };
            let approved = !approvals.is_empty();
            let found = self.stale_read(evidence, approved)?;
            let stale = match found {
                Some(read) => Some(read),
                None => self.moved_authority(&approvals)?,
            };
            if let Some((read, field)) = stale {
                return Ok(Some(WorkflowStaleEvidence {
                    instance,
                    read,
                    field,
                }));
            }
        }
        Ok(None)
    }

    fn usage(
        &self,
        evidence: EntityId,
        transitions: &[WorkflowTransitionFacts],
        latest: &BTreeMap<EntityId, &WorkflowTransitionFacts>,
    ) -> Result<Use, Denial> {
        let kind = self.layout.approval_evidence_relation;
        let approvals = self.holder.edges(evidence, kind, Direction::Incoming)?;
        if approvals.is_empty() {
            return Ok(Use::Collected);
        }
        let mut standing = Vec::new();
        for approval in approvals {
            let decided = latest
                .values()
                .find(|transition| transition.approval == Some(approval.other));
            if let Some(decided) = decided
                && !self.performed(approval.other, decided, transitions)?
            {
                standing.push(approval.other);
            }
        }
        Ok(match standing.is_empty() {
            true => Use::Spent,
            false => Use::Approved(standing),
        })
    }

    /// Whether the operation an approval was of has run since.
    fn performed(
        &self,
        approval: EntityId,
        decided: &WorkflowTransitionFacts,
        transitions: &[WorkflowTransitionFacts],
    ) -> Result<bool, Denial> {
        let layout = self.layout;
        let target = self
            .holder
            .text(approval, &layout.approval.target_operation)?;
        for later in transitions {
            if later.receipted
                && later.occurrence > decided.occurrence
                && self.holder.text(later.node, &layout.node.member)? == target
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn stale_read(
        &self,
        evidence: EntityId,
        approved: bool,
    ) -> Result<Option<(EntityId, Option<AspectFieldLocator>)>, Denial> {
        let kind = self.layout.evidence_dependency_relation;
        for edge in self.holder.edges(evidence, kind, Direction::Outgoing)? {
            let read = self.decode(edge.other)?;
            let (holder, other) = (read.at(self.holder)?, read.at(self.other)?);
            for base in self.bases {
                let sides = EvidenceSides {
                    stamp: read.stamp,
                    holder,
                    other,
                    base: read.at(base)?,
                    carried: self.carried,
                    approved,
                };
                if evidence_stale(sides) {
                    return Ok(Some((read.entity, read.field().cloned())));
                }
            }
        }
        Ok(None)
    }

    /// The approver or the grant of an approval, where the other side changed it,
    /// or the approved record, where the other side retired it.
    fn moved_authority(
        &self,
        approvals: &[EntityId],
    ) -> Result<Option<(EntityId, Option<AspectFieldLocator>)>, Denial> {
        let fields = &self.layout.approval;
        let approver = [
            &fields.approver_partition,
            &fields.approver_slot,
            &fields.approver_generation,
        ];
        let grant = [
            &fields.grant_partition,
            &fields.grant_slot,
            &fields.grant_generation,
        ];
        let scope = [
            &fields.scope_partition,
            &fields.scope_slot,
            &fields.scope_generation,
        ];
        for approval in approvals {
            for named in [approver, grant] {
                let Some(record) = self.holder.named(*approval, named)? else {
                    return Err(Denial::RecordUnreadable);
                };
                let now = self.other.entity(record)?;
                for base in self.bases {
                    if base.entity(record)? != now {
                        return Ok(Some((record, None)));
                    }
                }
            }
            let Some(record) = self.holder.named(*approval, scope)? else {
                return Err(Denial::RecordUnreadable);
            };
            for base in self.bases {
                if base.holds(record)? && !self.other.holds(record)? {
                    return Ok(Some((record, None)));
                }
            }
        }
        Ok(None)
    }

    fn decode(&self, dependency: EntityId) -> Result<EvidenceRead, Denial> {
        let (fields, view) = (&self.layout.evidence_dependency, self.holder);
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
}

/// The last run of each node.
fn latest_of_each_node(
    transitions: &[WorkflowTransitionFacts],
) -> BTreeMap<EntityId, &WorkflowTransitionFacts> {
    let mut latest: BTreeMap<EntityId, &WorkflowTransitionFacts> = BTreeMap::new();
    for transition in transitions {
        let held = latest.entry(transition.node).or_insert(transition);
        if transition.occurrence > held.occurrence {
            *held = transition;
        }
    }
    latest
}

/// One fact evidence read, and the revision it read it at.
struct EvidenceRead {
    entity: EntityId,
    stamp: u64,
    of: ReadOf,
}

enum ReadOf {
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
    fn field(&self) -> Option<&AspectFieldLocator> {
        match &self.of {
            ReadOf::Field(locator) => Some(locator),
            _ => None,
        }
    }

    /// What one commit holds of the fact.
    fn at(&self, at: &WorkflowView<'_>) -> Result<u64, Denial> {
        let (view, execution) = at.projection();
        let unreadable = |_| Denial::RecordUnreadable;
        let holds = |held| if held { HOLDS } else { FAILS };
        Ok(match &self.of {
            ReadOf::Entity(kind) => {
                let held = at.entity(self.entity)?;
                holds(held.is_some_and(|(held, _)| kind.is_none_or(|kind| kind == held)))
            }
            ReadOf::Aspect(aspect, presence) => {
                let read = view.read_entity_aspect_version(execution, self.entity, aspect);
                let version = read.map_err(|_| Denial::RecordUnreadable)?;
                match presence {
                    Some(present) => holds(version.is_some_and(|at| at.is_some() == *present)),
                    None => version.flatten().map_or(0, |at| revision(at, false)),
                }
            }
            ReadOf::Field(locator) => {
                let read = view.entity_field_revision(execution, self.entity, locator);
                read.map_err(unreadable)?.map_or(0, |at| {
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
}
