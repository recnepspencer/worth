//! One required, shared canonical member roster; clones keep its original bill.
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use serde::{Deserialize, Serialize};
use std::{alloc::Layout, sync::Arc};
use worth_execution::{ExecutionMemoryReservation, ExecutionRequest};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableMemberLocator;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CanonicalCheckpointMember {
    pub(crate) position: PatchStreamPosition,
    pub(crate) member: RelationalDurableMemberLocator,
    pub(super) parts: Option<Arc<[RelationalDurableMemberLocator]>>,
    #[serde(skip)]
    pub(super) parts_memory: Option<Arc<ExecutionMemoryReservation>>,
}

impl PartialEq for CanonicalCheckpointMember {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position && self.member == other.member && self.parts == other.parts
    }
}
impl Eq for CanonicalCheckpointMember {}

impl CanonicalCheckpointMember {
    pub(crate) fn physical_members(&self) -> &[RelationalDurableMemberLocator] {
        self.parts
            .as_deref()
            .unwrap_or_else(|| std::slice::from_ref(&self.member))
    }
}

#[derive(Debug)]
struct Backing {
    entries: Box<[CanonicalCheckpointMember]>,
    _memory: Option<Arc<ExecutionMemoryReservation>>,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct CanonicalCheckpointMembers(Option<Arc<Backing>>);
impl CanonicalCheckpointMembers {
    pub(crate) fn entries(&self) -> &[CanonicalCheckpointMember] {
        self.0.as_ref().map_or(&[], |owner| &owner.entries)
    }
    pub(crate) fn member(
        &self,
        position: PatchStreamPosition,
    ) -> Option<&CanonicalCheckpointMember> {
        let offset = usize::try_from(position.0.checked_sub(1)?).ok()?;
        self.entries()
            .get(offset)
            .filter(|row| row.position == position)
    }
    pub(crate) fn allocation_bytes(count: usize) -> Option<u64> {
        if count == 0 {
            return Some(0);
        }
        let control =
            worth_foundational::allocation_layout::arc_layout(Layout::new::<Backing>()).ok()?;
        u64::try_from(
            control.size().checked_add(
                Layout::array::<CanonicalCheckpointMember>(count)
                    .ok()?
                    .size(),
            )?,
        )
        .ok()
    }
    pub(crate) fn reserve(
        count: usize,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<
        Option<ExecutionMemoryReservation>,
        contracts::execution::denial_cause::RelationalExecutionDenialCause,
    > {
        if count == 0 {
            request.check_live().map_err(
                contracts::execution::denial_cause::RelationalExecutionDenialCause::from,
            )?;
            return Ok(None);
        }
        let size = Self::allocation_bytes(count).ok_or(
            contracts::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow,
        )?;
        request.reserve_retained_memory(size).map_err(Into::into)
    }
    pub(crate) fn from_reserved(
        entries: Vec<CanonicalCheckpointMember>,
        memory: Option<ExecutionMemoryReservation>,
    ) -> Self {
        if entries.is_empty() {
            return Self::default();
        }
        Self(Some(Arc::new(Backing {
            entries: entries.into_boxed_slice(),
            _memory: memory.map(Arc::new),
        })))
    }
    pub(crate) fn attach(
        &mut self,
        memory: Option<ExecutionMemoryReservation>,
    ) -> Result<(), Option<ExecutionMemoryReservation>> {
        let Some(owner) = &mut self.0 else {
            return Ok(());
        };
        let Some(owner) = Arc::get_mut(owner).filter(|owner| owner._memory.is_none()) else {
            return Err(memory);
        };
        let memory = memory.map(Arc::new);
        for row in &mut owner.entries {
            if row.parts.is_some() {
                row.parts_memory = memory.clone();
            }
        }
        owner._memory = memory;
        Ok(())
    }
}
impl PartialEq for CanonicalCheckpointMembers {
    fn eq(&self, other: &Self) -> bool {
        self.entries() == other.entries()
    }
}
impl Eq for CanonicalCheckpointMembers {}
impl Serialize for CanonicalCheckpointMembers {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.entries().serialize(serializer)
    }
}
impl<'de> Deserialize<'de> for CanonicalCheckpointMembers {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Roster;
        impl<'de> serde::de::Visitor<'de> for Roster {
            type Value = CanonicalCheckpointMembers;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("the complete ordered canonical member sequence")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Self::Value, A::Error> {
                let count = seq.size_hint().ok_or_else(|| {
                    serde::de::Error::custom("canonical roster length is required")
                })?;
                let mut rows = Vec::with_capacity(count);
                while let Some(row) = seq.next_element()? {
                    if rows.len() == count {
                        return Err(serde::de::Error::custom(
                            "canonical roster exceeds declared length",
                        ));
                    }
                    rows.push(row);
                }
                if rows.len() != count {
                    return Err(serde::de::Error::custom("canonical roster is truncated"));
                }
                Ok(CanonicalCheckpointMembers::from_reserved(rows, None))
            }
        }
        deserializer.deserialize_seq(Roster)
    }
}

pub(crate) fn validate(
    manifest: &crate::durability::data::RelationalCheckpointManifestDraft,
    request: &ExecutionRequest<'_, '_>,
) -> Result<(), contracts::durability::data::recovery_stop::RelationalRecoveryStop> {
    use crate::durability::data::{DurabilityError, RecoveryFailureClass, RelationalRecoveryStop};
    let malformed = || {
        DurabilityError::new(
            RecoveryFailureClass::CorruptCheckpoint,
            "canonical member inventory is not the exact indexed prefix",
        )
    };
    let rows = manifest.canonical_members.entries();
    if rows.len() as u64 != manifest.commits.count {
        return Err(malformed().into());
    }
    let physical_count = rows
        .iter()
        .map(|row| row.physical_members().len())
        .sum::<usize>();
    let scratch = std::alloc::Layout::array::<RelationalDurableMemberLocator>(
        physical_count
            .checked_add(rows.len())
            .ok_or_else(malformed)?,
    )
    .map_err(|_| malformed())?;
    let _memory = request
        .reserve_retained_memory(scratch.size() as u64)
        .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?;
    let mut members = Vec::with_capacity(physical_count);
    let mut originals = Vec::with_capacity(rows.len());
    for (ordinal, row) in rows.iter().enumerate() {
        request
            .consult()
            .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))?;
        if row.position.0 != ordinal as u64 + 1 || row.member.length < 66 {
            return Err(malformed().into());
        }
        if let Some(parts) = &row.parts {
            let total = parts
                .iter()
                .try_fold(0u64, |sum, part| sum.checked_add(part.length));
            if parts.len() < 2
                || parts.iter().any(|part| part.length == 0)
                || total != Some(row.member.length)
            {
                return Err(malformed().into());
            }
        }
        originals.push(row.member);
        members.extend_from_slice(row.physical_members());
    }
    originals.sort_unstable();
    if originals.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(malformed().into());
    }
    members.sort_unstable();
    members.dedup();
    let canonical = |member| members.binary_search(&member).is_ok();
    if canonical(manifest.derived_indexes)
        || manifest
            .managed_indexes
            .iter()
            .flat_map(|entry| &entry.chunks)
            .any(|member| canonical(*member))
        || manifest.commits.page_members().any(canonical)
        || manifest
            .roots
            .iter()
            .flat_map(|root| &root.regions)
            .chain(&manifest.mirror)
            .any(|leaf| leaf.leaf_members().any(canonical))
        || manifest.history_dependencies.iter().any(|dependency| {
            canonical(dependency.member) || dependency.bases.iter().any(|member| canonical(*member))
        })
        || manifest
            .symbols
            .iter()
            .chain(&manifest.lineage)
            .any(|page| canonical(page.member))
        || manifest
            .symbol_buckets
            .iter()
            .any(|bucket| bucket.pages.iter().any(|member| canonical(*member)))
        || manifest
            .lineage_events
            .iter()
            .any(|page| canonical(page.member))
        || manifest.naming.page_members().into_iter().any(canonical)
    {
        return Err(malformed().into());
    }
    Ok(())
}

pub(crate) fn prepare_decode(
    payload: &[u8],
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    Option<ExecutionMemoryReservation>,
    contracts::durability::data::recovery_stop::RelationalRecoveryStop,
> {
    use crate::durability::data::{DurabilityError, RecoveryFailureClass, RelationalRecoveryStop};
    use contracts::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload;
    use contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal as Refusal;
    let mut roster = None;
    let mut manifest_seen = false;
    let mut parts = 0_u64;
    let scanned = BorrowedPayload(payload).fields(request, |name, value| {
        if name == "manifest" {
            if manifest_seen {
                return Err(Refusal::PayloadDecode {
                    detail: "duplicate checkpoint manifest".into(),
                });
            }
            manifest_seen = true;
            value.fields(request, |name, value| {
                if name == "canonical_members" {
                    if roster.is_some() {
                        return Err(Refusal::PayloadDecode {
                            detail: "duplicate canonical member inventory".into(),
                        });
                    }
                    roster = Some(value.elements(request, |row| {
                        let chunks = row.field("parts", request)?;
                        if !chunks.is_none() {
                            let count = chunks.elements(request, |_| Ok(()))?;
                            let cost = worth_foundational::allocation_layout::arc_slice_bytes::<RelationalDurableMemberLocator>(count)
                                .and_then(|bytes| u64::try_from(bytes).ok())
                                .ok_or(Refusal::Request(contracts::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow))?;
                            parts = parts.checked_add(cost).ok_or(Refusal::Request(
                                contracts::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow))?;
                        }
                        Ok(())
                    })?);
                }
                Ok(())
            })?;
        }
        Ok(())
    });
    scanned.map_err(|cause| match cause {
        Refusal::Request(cause) => RelationalRecoveryStop::Request(cause),
        cause => DurabilityError::new(
            RecoveryFailureClass::CorruptCheckpoint,
            format!("canonical inventory preflight: {cause:?}"),
        )
        .into(),
    })?;
    let count = roster.ok_or_else(|| {
        DurabilityError::new(
            RecoveryFailureClass::CorruptCheckpoint,
            "canonical member inventory is required",
        )
    })?;
    if count == 0 {
        return CanonicalCheckpointMembers::reserve(count, request)
            .map_err(RelationalRecoveryStop::Request);
    }
    let overflow = || {
        RelationalRecoveryStop::Request(
            contracts::execution::denial_cause::RelationalExecutionDenialCause::MemoryOverflow,
        )
    };
    let bytes = CanonicalCheckpointMembers::allocation_bytes(count)
        .and_then(|bytes| bytes.checked_add(parts))
        .ok_or_else(overflow)?;
    request
        .reserve_retained_memory(bytes)
        .map_err(|cause| RelationalRecoveryStop::Request(cause.into()))
}

#[cfg(test)]
pub mod tests;
