//! Read-only archive of the real recorder's members and canonical commit artifacts.
use contracts::publication::patch::data::patch_position::PatchStreamPosition;
use contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use std::{
    collections::BTreeMap,
    io::Read as _,
    path::{Path, PathBuf},
    sync::Arc,
};
use worth_relational_contracts::internal_port as contracts;
use worth_relational_durability::internal_port::durability::data::*;
use worth_relational_durability::internal_port::durability::published_medium::recovery_source::{
    RelationalDurableCheckpointSource, RelationalDurableRecoverySource,
};
use worth_relational_storage::internal_port::durability::medium::read_protection::refusal::RelationalDurableOwnedReadRefusal as Refusal;
use worth_relational_storage::internal_port::durability::medium::*;
#[derive(Debug)]
pub struct Source {
    members: BTreeMap<RelationalDurableMemberLocator, Member>,
    commits: BTreeMap<PatchStreamPosition, Vec<u8>>,
}
impl Source {
    /// The capture's own external members, without its canonical commits.
    pub fn members_of(native: &RelationalNativeCheckpoint) -> Arc<dyn RelationalDurableColdSource> {
        Arc::new(Self {
            members: capture_members(native, None),
            commits: BTreeMap::new(),
        })
    }
    pub fn archive(
        native: RelationalNativeCheckpoint,
        directory: Option<&Path>,
        artifacts: impl Iterator<Item = Result<
            worth_relational_durability::internal_port::durability::canonical_commit_artifact::RelationalCanonicalCommitArtifact,
            contracts::durability::canonical_commit_artifact::encode_denial::RelationalCanonicalCommitArtifactEncodeDenial,
        >>,
    ) -> RelationalDurableRecoverySource {
        if let Some(directory) = directory {
            std::fs::create_dir(directory).expect("fresh Native checkpoint archive directory");
        }
        let members = capture_members(&native, directory);
        let commits = artifacts
            .map(|artifact| {
                let artifact = artifact.expect("the actual retained commit encodes");
                (artifact.position(), artifact.as_bytes().to_vec())
            })
            .collect();
        let covered = native.covered_position().expect("recorded position");
        let transitions = native
            .covered_branch_transitions()
            .expect("recorded branch coverage");
        let native = if let Some(directory) = directory {
            let path = directory.join("checkpoint");
            std::fs::write(&path, native.bytes()).expect("archive the Native manifest");
            RelationalNativeCheckpoint::from_untrusted_bytes(
                std::fs::read(path).expect("reopen the Native manifest"),
            )
        } else {
            native
        };
        RelationalDurableRecoverySource::new(
            Some(RelationalDurableCheckpointSource::new(
                covered,
                transitions,
                native,
            )),
            Vec::new(),
            Vec::new(),
            Arc::new(Self { members, commits }),
        )
    }
}
impl Source {
    fn owned(
        request: &worth_execution::ExecutionRequest<'_, '_>,
        original: &(dyn std::any::Any + Send + Sync),
        read: impl FnOnce() -> Result<Vec<u8>, Cause>,
    ) -> Result<worth_execution::ExecutionImmutableBytes, Refusal> {
        if !original.is::<()>() {
            return Err(Refusal::ForeignProtection);
        }
        request
            .check_live()
            .map_err(|cause| Refusal::Request(cause.into()))?;
        let bytes = read().map_err(Refusal::Storage)?;
        let mut output =
            worth_execution::ExecutionRequestArrayBuilder::<u8>::allocate(*request, bytes.len())
                .map_err(Refusal::Buffer)?;
        output.extend_from_slice(&bytes).map_err(Refusal::Buffer)?;
        output.seal_immutable_bytes().map_err(Refusal::Buffer)
    }
}
// The archive owns immutable copies only: its protection and member custody
// are unit payloads with no physical pin, like the inline checkpoint source.
impl RelationalDurableColdSource for Source {
    fn checkpoint_read_protection(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<(RelationalDurableReadBounds, RelationalDurableReadPayload), Refusal> {
        request
            .check_live()
            .map_err(|cause| Refusal::Request(cause.into()))?;
        let canonical = self
            .commits
            .keys()
            .next_back()
            .copied()
            .unwrap_or(PatchStreamPosition(0));
        Ok((
            RelationalDurableReadBounds {
                selected_checkpoint: true,
                canonical,
                transitions:
                    contracts::branch::transition::sequence::RelationalBranchTransitionSequence(0),
            },
            Box::new(()),
        ))
    }
    fn checkpoint_selected_read_protection(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<RelationalDurableReadPayload, Refusal> {
        self.checkpoint_read_protection(request)
            .map(|(_, original)| original)
    }
    fn read_member_owned(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        original: &(dyn std::any::Any + Send + Sync),
        member: RelationalDurableMemberLocator,
        limit: u64,
    ) -> Result<worth_execution::ExecutionImmutableBytes, Refusal> {
        Self::owned(request, original, || self.read_member(member, limit))
    }
    fn read_commit_owned(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        original: &(dyn std::any::Any + Send + Sync),
        position: PatchStreamPosition,
        limit: u64,
    ) -> Result<worth_execution::ExecutionImmutableBytes, Refusal> {
        Self::owned(request, original, || self.read_commit(position, limit))
    }
    fn validate_member_custody_retirement(
        &self,
        original: &(dyn std::any::Any + Send + Sync),
    ) -> Result<(), RelationalDurableMemberRetirementRefusal> {
        if original.is::<()>() {
            Ok(())
        } else {
            Err(RelationalDurableMemberRetirementRefusal::ForeignCustody)
        }
    }
    fn advance_member_custody_retirement(
        &self,
        _execution: &worth_execution::ExecutionRequest<'_, '_>,
        original: &mut (dyn std::any::Any + Send + Sync),
    ) -> RelationalDurableMemberRetirementObservation {
        match self.validate_member_custody_retirement(original) {
            Ok(()) => RelationalDurableMemberRetirementObservation::Complete,
            Err(cause) => RelationalDurableMemberRetirementObservation::Refused(cause),
        }
    }
    fn retain_members_for_request(
        &self,
        request: &worth_execution::ExecutionRequest<'_, '_>,
        _members: &[RelationalDurableMemberLocator],
        issuer: std::sync::Weak<dyn RelationalDurableColdSource>,
    ) -> Result<RelationalDurableMemberCustody, Refusal> {
        RelationalDurableMemberCustody::try_new_from_source_for_request(issuer, request, || Ok(()))
    }
    fn retain_members(
        &self,
        _: &[RelationalDurableMemberLocator],
    ) -> Result<RelationalDurableMemberCustody, Cause> {
        Ok(RelationalDurableMemberCustody::new(()))
    }
    fn read_member(
        &self,
        key: RelationalDurableMemberLocator,
        limit: u64,
    ) -> Result<Vec<u8>, Cause> {
        self.members
            .get(&key)
            .ok_or(Cause::MissingMember)?
            .read(limit)
    }
    fn read_commit(&self, key: PatchStreamPosition, limit: u64) -> Result<Vec<u8>, Cause> {
        bounded(self.commits.get(&key), limit)
    }
}
fn bounded(bytes: Option<&Vec<u8>>, limit: u64) -> Result<Vec<u8>, Cause> {
    let bytes = bytes.ok_or(Cause::MissingMember)?;
    if bytes.len() as u64 > limit {
        return Err(Cause::LimitExceeded {
            length: bytes.len() as u64,
            limit,
        });
    }
    Ok(bytes.clone())
}

fn capture_members(
    checkpoint: &RelationalNativeCheckpoint,
    directory: Option<&Path>,
) -> BTreeMap<RelationalDurableMemberLocator, Member> {
    checkpoint
        .members()
        .iter()
        .enumerate()
        .map(|(index, member)| match member {
            RelationalCheckpointMember::New { locator, bytes } => {
                let member = match directory {
                    Some(directory) => {
                        let path = directory.join(format!("member-{index}"));
                        std::fs::write(&path, bytes.as_ref()).expect("archive the captured member");
                        Member::File(path)
                    }
                    None => Member::Memory(bytes.to_vec()),
                };
                (*locator, member)
            }
            _ => panic!("first external capture owns its actual members"),
        })
        .collect()
}

#[derive(Debug)]
enum Member {
    Memory(Vec<u8>),
    File(PathBuf),
}

impl Member {
    fn read(&self, limit: u64) -> Result<Vec<u8>, Cause> {
        match self {
            Self::Memory(bytes) => bounded(Some(bytes), limit),
            Self::File(path) => {
                let file = std::fs::File::open(path).map_err(|_| Cause::MissingMember)?;
                let length = file.metadata().map_err(|_| Cause::Damaged)?.len();
                if length > limit {
                    return Err(Cause::LimitExceeded { length, limit });
                }
                let mut bytes = Vec::new();
                file.take(length.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|_| Cause::Damaged)?;
                if bytes.len() as u64 != length {
                    return Err(Cause::Damaged);
                }
                Ok(bytes)
            }
        }
    }
}
