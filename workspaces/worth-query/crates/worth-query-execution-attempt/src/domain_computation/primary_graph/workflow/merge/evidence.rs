//! Whether what an instance's evidence rests on stands after a merge.
use std::collections::BTreeMap;

use worth_foundational::facade::AspectFieldLocator;
use worth_merge_algebra::causal_recompute::verify_causal_read_set_currency;
use worth_merge_algebra::rebac_merge_gate::{detect_grant_mutation, GrantStanding};
use worth_merge_algebra::workflow::{evidence_stale, EvidenceSides};
use worth_relational::facade::identity::EntityId;
use worth_relational::facade::runtime::RelationalAdjacencyDirection as Direction;
use worth_relational::facade::transactions::canonical_aspect_value_bytes;

use super::instance::{latest_of_each_node, WorkflowInstances, WorkflowTransitionFacts};
use super::view::WorkflowView;
use super::WorkflowMergeDenial as Denial;
use super::WorkflowMergedRecords;
use crate::domain_computation::primary_graph::workflow::schema::WorthQueryWorkflowLayout;

mod read;

use read::{EvidenceRead, ReadOf};

/// A side of a merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowMergeSide {
    Target,
    Source,
}

/// Why evidence does not stand after a merge.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum WorkflowEvidenceCause {
    /// The other side changed what the evidence read.
    ReadChanged,
    /// What the evidence read had changed already on the side that holds it.
    ReadFell,
    /// The other side holds the record the evidence read under another identity.
    ReadRemapped,
    /// The other side changed the approver.
    ApproverChanged,
    /// The other side changed the grant the approval was authorized by.
    GrantChanged,
    /// The other side removed the approved record.
    ApprovedRecordRemoved,
}

/// What some evidence read, which would not be as it was read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkflowStaleEvidence {
    pub instance: EntityId,
    pub cause: WorkflowEvidenceCause,
    /// The side that holds the evidence.
    pub held_on: WorkflowMergeSide,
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
    pub(super) merged: &'s dyn WorkflowMergedRecords,
    pub(super) held_on: WorkflowMergeSide,
}

/// A record evidence does not stand on, and why.
type Stale = (EntityId, Option<AspectFieldLocator>, WorkflowEvidenceCause);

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
            if let Some((read, field, cause)) = stale {
                return Ok(Some(WorkflowStaleEvidence {
                    instance,
                    cause,
                    held_on: self.held_on,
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
        let held = WorkflowInstances {
            layout: self.layout,
            view: self.holder,
        };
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
                && held.outstanding(approval.other, decided, transitions)?
            {
                standing.push(approval.other);
            }
        }
        Ok(match standing.is_empty() {
            true => Use::Spent,
            false => Use::Approved(standing),
        })
    }

    fn stale_read(&self, evidence: EntityId, approved: bool) -> Result<Option<Stale>, Denial> {
        let kind = self.layout.evidence_dependency_relation;
        for edge in self.holder.edges(evidence, kind, Direction::Outgoing)? {
            let read = EvidenceRead::decode(self.layout, self.holder, edge.other)?;
            if let Some(cause) = self.read_stale(&read, approved)? {
                return Ok(Some((read.entity, read.field().cloned(), cause)));
            }
        }
        Ok(None)
    }

    /// Why one fact evidence read does not stand, if it does not.
    fn read_stale(
        &self,
        read: &EvidenceRead,
        approved: bool,
    ) -> Result<Option<WorkflowEvidenceCause>, Denial> {
        use WorkflowEvidenceCause as Cause;
        if !self.merged.one_identity(read.entity) {
            return Ok(Some(Cause::ReadRemapped));
        }
        let holder_stands = read.revision(self.holder)? == read.stamp;
        if let Some(current) = self.field_currency(read, holder_stands)? {
            return Ok((!current).then_some(Cause::ReadChanged));
        }
        for base in self.bases {
            let sides = EvidenceSides {
                holder_stands,
                other_stands: read.revision(self.other)? == read.stamp,
                other_changed: read.held(self.other)? != read.held(base)?,
                holder_rewrites: read.written(self.holder)? != read.written(base)?,
                other_rewrites: read.written(self.other)? != read.written(base)?,
                joined: matches!(read.of, ReadOf::Aspect(_, Some(_))),
                carried: self.held_on == WorkflowMergeSide::Source,
                approved,
            };
            if evidence_stale(sides) {
                return Ok(Some(match holder_stands {
                    true => Cause::ReadChanged,
                    false => Cause::ReadFell,
                }));
            }
        }
        Ok(None)
    }

    fn field_currency(
        &self,
        read: &EvidenceRead,
        holder_stands: bool,
    ) -> Result<Option<bool>, Denial> {
        let ReadOf::Field(locator) = &read.of else {
            return Ok(None);
        };
        // Evidence that fell on its issuing branch keeps the existing custody
        // rules. A merge cannot revive an approval after an intervening edit.
        if !holder_stands || matches!(read.stamp, 0 | u64::MAX) {
            return Ok(None);
        }
        let Some(merged) = self.merged.field(read.entity, locator)? else {
            return Ok(None);
        };
        let observed = read.field_image(self.holder, locator)?;
        let merged = merged.as_ref().map(canonical_aspect_value_bytes);
        Ok(Some(verify_causal_read_set_currency(
            std::slice::from_ref(&observed),
            std::slice::from_ref(&merged),
        )))
    }

    /// The approver or the grant of an approval, where the other side changed it,
    /// or the approved record, where the other side removed it.
    fn moved_authority(&self, approvals: &[EntityId]) -> Result<Option<Stale>, Denial> {
        use WorkflowEvidenceCause as Cause;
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
        let named = [
            (approver, Cause::ApproverChanged),
            (grant, Cause::GrantChanged),
            (scope, Cause::ApprovedRecordRemoved),
        ];
        for approval in approvals {
            for (named, cause) in named {
                let record = self.holder.named(*approval, named)?;
                let record = record.ok_or(Denial::RecordUnreadable)?;
                if !self.merged.one_identity(record) {
                    return Ok(Some((record, None, Cause::ReadRemapped)));
                }
                let now = self.other.entity(record)?;
                let mut kept = Vec::with_capacity(self.bases.len());
                for base in self.bases {
                    let before = base.entity(record)?;
                    kept.push(match cause {
                        Cause::ApprovedRecordRemoved => before.is_none() || now.is_some(),
                        _ => before == now,
                    });
                }
                let moved = match cause {
                    // The grant the approval was authorized by, revoked or
                    // changed by the other side since a base.
                    Cause::GrantChanged => detect_grant_mutation(&kept) == GrantStanding::Stale,
                    _ => kept.contains(&false),
                };
                if moved {
                    return Ok(Some((record, None, cause)));
                }
            }
        }
        Ok(None)
    }
}

pub mod court_doors_for_test;
