//! Exact member transport shares the selected region's terminal damage state.
use super::*;
use crate::durability::medium::RelationalDurableMemberCustody;
use crate::storage::data::checkpoint_member::RelationalCheckpointMember;
use std::collections::{BTreeMap, BTreeSet};
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCauseOwnerPort as _;

#[derive(Debug)]
struct RegionMemberExport {
    owner: Arc<RelationalRegionResidency>,
    sources: BTreeMap<RelationalDurableMemberLocator, Arc<dyn RelationalDurableColdSource>>,
}
impl RelationalRegionResidency {
    /// A layered cold region's member its source still holds in memory.
    pub fn overlay_member(
        &self,
        member: RelationalDurableMemberLocator,
    ) -> Option<crate::durability::medium::cold_source::OverlayRead> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.physical.as_ref()?.source()?.overlay_member(member)
    }

    pub fn checkpoint_export_sources(
        self: &Arc<Self>,
        members: &[RelationalCheckpointMember],
        fallback: Option<Arc<dyn RelationalDurableColdSource>>,
    ) -> Result<
        BTreeMap<
            RelationalDurableMemberLocator,
            (
                RelationalStorageSubject,
                Arc<dyn RelationalDurableColdSource>,
            ),
        >,
        RelationalStorageUnavailable,
    > {
        self.check_damage()?;
        let required = members
            .iter()
            .filter_map(|member| match member {
                RelationalCheckpointMember::Carried { locator } => Some(*locator),
                RelationalCheckpointMember::New { .. }
                | RelationalCheckpointMember::Placed { .. } => None,
            })
            .collect::<BTreeSet<_>>();
        let mut sources = BTreeMap::new();
        if let Some(source) = fallback {
            sources.extend(required.iter().map(|member| (*member, source.clone())));
        }
        if let Some(cold) = &self.backing {
            let source = self
                .state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .physical
                .as_ref()
                .and_then(|physical| physical.source())
                .cloned()
                .ok_or_else(|| self.failure(Cause::SourceUnavailable))?;
            let mut backed = cold.history_members.members(cold.history);
            backed.extend(cold.leaf().leaf_members());
            sources.extend(
                backed
                    .intersection(&required)
                    .map(|member| (*member, source.clone())),
            );
        }
        if let Some(lease) = self.lease_checkpoint_contents()? {
            let partition = lease.checkpoint_contents();
            for prefix in partition
                .entity_arena
                .history_prefixes
                .iter()
                .flatten()
                .chain(partition.relation_arena.history_prefixes.iter().flatten())
            {
                let source = prefix.source().map_err(|cause| self.failure(cause))?;
                sources.extend(
                    prefix
                        .history_members
                        .members(prefix.member)
                        .intersection(&required)
                        .map(|member| (*member, source.clone())),
                );
            }
        }
        if sources.len() != required.len() {
            return Err(self.failure(Cause::SourceUnavailable));
        }
        let export: Arc<dyn RelationalDurableColdSource> = Arc::new(RegionMemberExport {
            owner: self.clone(),
            sources,
        });
        Ok(required
            .into_iter()
            .map(|member| {
                (
                    member,
                    (
                        RelationalStorageSubject::Region(self.partition_id),
                        export.clone(),
                    ),
                )
            })
            .collect())
    }
}
impl RelationalDurableColdSource for RegionMemberExport {
    fn retain_members(
        &self,
        members: &[RelationalDurableMemberLocator],
    ) -> Result<RelationalDurableMemberCustody, Cause> {
        let custody = members
            .iter()
            .map(|member| {
                self.sources
                    .get(member)
                    .ok_or(Cause::SourceUnavailable)?
                    .retain_members(&[*member])
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(RelationalDurableMemberCustody::new(custody))
    }
    fn read_member(
        &self,
        member: RelationalDurableMemberLocator,
        limit: u64,
    ) -> Result<Vec<u8>, Cause> {
        let _state = self
            .owner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        self.owner.check_damage().map_err(|failure| failure.cause)?;
        let source = self.sources.get(&member).ok_or(Cause::SourceUnavailable)?;
        let result = if member.length > limit {
            Err(Cause::LimitExceeded {
                length: member.length,
                limit,
            })
        } else {
            source.read_member(member, limit)
        }
        .and_then(|bytes| {
            if crate::storage::data::member_frame::locator(&bytes) != member {
                return Err(Cause::IntegrityMismatch);
            }
            Ok(bytes)
        });
        if let Err(cause) = &result
            && cause.is_proven_damage()
        {
            let _ = self.owner.damage.set(self.owner.failure(*cause));
        }
        result
    }
    fn read_commit(
        &self,
        _: crate::publication::patch::data::PatchStreamPosition,
        _: u64,
    ) -> Result<Vec<u8>, Cause> {
        Err(Cause::SourceUnavailable)
    }
}
