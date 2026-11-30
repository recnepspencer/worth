//! What the journal last recorded about each reference's protection and tag.
//!
//! A recorded decision is replayed, never judged again: whoever made it may no
//! longer hold the ability it was made with.
use super::*;
use crate::branch::ReferencePolicyState;
use crate::durability::artifact::WorldReferencePolicyChange as Change;
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::HomeIncarnation;

impl WorldCheckpointImage {
    pub(in crate::durability) fn resolve_reference_policies(
        &self,
        incarnation: HomeIncarnation,
    ) -> Result<(), Denial> {
        for (position, (record, _)) in &self.reference_policies {
            let WorldRecord::ReferencePolicy(policy) = &record.record else {
                return Err(Denial::WrongJournal);
            };
            if policy.publishing_incarnation > incarnation {
                return Err(Denial::FutureIncarnation);
            }
            let reference = self
                .recorded_reference(&policy.head)
                .ok_or(Denial::MissingPredecessor)?;
            if reference.origin_position() >= *position
                || self
                    .retired_branches
                    .get(&policy.head.incarnation)
                    .is_some_and(|retired| retired.position() < *position)
            {
                return Err(Denial::BranchLineage);
            }
        }
        Ok(())
    }

    /// Replay protection changes, tags and root adoptions in journal order.
    pub(crate) fn replay_reference_policies(
        &self,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<BTreeMap<DurableProductBranchIncarnation, ReferencePolicyState>, Denial> {
        let mut policies: BTreeMap<_, ReferencePolicyState> = BTreeMap::new();
        let mut adoptions = self.root_adoptions.iter().peekable();
        let mut changes = self.reference_policies.iter().peekable();
        loop {
            request.consult().map_err(|cause| {
                Denial::Medium(crate::durability::WorldDurableMediumDenial::Request(cause))
            })?;
            let adoption_next = match (adoptions.peek(), changes.peek()) {
                (None, None) => return Ok(policies),
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some((adopted, _)), Some((changed, _))) => adopted < changed,
            };
            let (_, (record, _)) = if adoption_next {
                adoptions.next()
            } else {
                changes.next()
            }
            .expect("the next record was peeked");
            match &record.record {
                WorldRecord::RootAdopted {
                    expected, selected, ..
                } => {
                    let handed = std::mem::take(
                        &mut policies.entry(expected.incarnation).or_default().protection,
                    );
                    policies
                        .entry(selected.incarnation)
                        .or_default()
                        .protection
                        .receive(handed);
                }
                WorldRecord::ReferencePolicy(policy) => {
                    let current = policies.entry(policy.head.incarnation).or_default();
                    match policy.change {
                        Change::Protection { state, .. } => {
                            if current.protection.epoch.checked_add(1) != Some(state.epoch) {
                                return Err(Denial::BranchLineage);
                            }
                            current.protection = state;
                        }
                        Change::Tag(tag) => {
                            if current.tag.replace(tag).is_some() {
                                return Err(Denial::DuplicateIdentity);
                            }
                        }
                    }
                }
                _ => return Err(Denial::WrongJournal),
            }
        }
    }
}
