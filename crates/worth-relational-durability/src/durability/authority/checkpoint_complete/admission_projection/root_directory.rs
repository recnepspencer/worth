//! The retained root roster carries logical references and exact immutable leaves.
//!
//! Each distinct leaf is written once, in the roster's shared region table
//! (`CHK28`), and each root names its leaves by position in it: the roots a
//! workspace's undo window retains share almost every leaf.
use super::reference;
use crate::durability::authority::checkpoint_complete::roots::CapturedRoots;
use crate::durability::data::checkpoint_roots::shared_regions::{
    shared_region_table, SharedRegionTable,
};
use crate::durability::data::RelationalCheckpointManifest;
use contracts::durability::data::native_checkpoint_capture_denial::RelationalNativeCheckpointCaptureDenial as Denial;
use serde::{
    ser::{SerializeSeq, SerializeStruct},
    Serialize, Serializer,
};
use worth_execution::{ExecutionImmutableBytes, ExecutionRequest};
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_contracts::internal_port as contracts;

pub(in crate::internal_port::durability::authority::checkpoint_complete) fn encode(
    manifest: &RelationalCheckpointManifest,
    originals: &CapturedRoots,
    request: &ExecutionRequest<'_, '_>,
) -> Result<ExecutionImmutableBytes, Denial> {
    super::encode(
        &RootDirectory {
            manifest,
            originals,
        },
        request,
    )
}

struct RootDirectory<'a> {
    manifest: &'a RelationalCheckpointManifest,
    originals: &'a CapturedRoots,
}
impl Serialize for RootDirectory<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let table = shared_region_table(&self.manifest.roots)
            .ok_or_else(|| serde::ser::Error::custom("checkpoint region table overflow"))?;
        let mut record = serializer.serialize_struct("CheckpointRootAdmissionDirectory", 4)?;
        record.serialize_field("regions", &table.regions)?;
        record.serialize_field("roots", &RootRows(self, &table))?;
        record.serialize_field("empty", &EmptyRows(self.manifest))?;
        record.serialize_field("schemas", &self.manifest.schemas)?;
        record.end()
    }
}
struct RootRows<'a>(&'a RootDirectory<'a>, &'a SharedRegionTable<'a>);
impl Serialize for RootRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.0.manifest.roots.len()))?;
        for (header, regions) in self.0.manifest.roots.iter().zip(&self.1.indexes) {
            let original = self
                .0
                .originals
                .get(header.commit_id)
                .ok_or_else(|| serde::ser::Error::custom("verified retained root missing"))?;
            sequence.serialize_element(&(
                Header {
                    commit: header.commit_id,
                    components: Components(&header.recorded_components),
                    schema: CanonicalDigestId::new(header.schema_carrier_digest),
                    regions,
                },
                original.output_publication_positions.checkpoint_view(),
            ))?;
        }
        sequence.end()
    }
}
#[derive(Serialize)]
struct Header<'a> {
    commit: contracts::history::data::coordinates::CommitId,
    components: Components<'a>,
    schema: CanonicalDigestId,
    /// Positions in the directory's shared region table.
    regions: &'a [u32],
}
struct Components<'a>(&'a [worth_relational_branch::internal_port::branch::basis_descriptor::RelationalBranchBasisDescriptor]);
impl Serialize for Components<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence = serializer.serialize_seq(Some(self.0.len()))?;
        for descriptor in self.0 {
            sequence.serialize_element(&reference::component(descriptor))?;
        }
        sequence.end()
    }
}
struct EmptyRows<'a>(&'a RelationalCheckpointManifest);
impl Serialize for EmptyRows<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut sequence =
            serializer.serialize_seq(Some(self.0.retained_empty_components.len()))?;
        for header in &self.0.retained_empty_components {
            sequence.serialize_element(&Empty {
                descriptor: reference::component(&header.descriptor),
                schema: CanonicalDigestId::new(header.schema_carrier_digest),
            })?;
        }
        sequence.end()
    }
}
#[derive(Serialize)]
struct Empty<'a> {
    descriptor: reference::Component<'a>,
    schema: CanonicalDigestId,
}

/// Join authenticated projections to the same CHK28 directory. The manifest's
/// serialized canonical leaf is not used to authenticate these meanings.
pub(in crate::internal_port::durability) fn validate_manifest(
    roots: &[u8],
    manifest: &RelationalCheckpointManifest,
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    (),
    contracts::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal,
> {
    use contracts::durability::canonical_commit_artifact::borrowed_payload::BorrowedPayload;
    use contracts::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal as Refusal;
    let select = |name| {
        contracts::durability::data::recovery_stop::account_work(request, roots.len() as u64)
            .map_err(contracts::durability::checkpoint_admission::refusal::native_stop)?;
        BorrowedPayload(roots)
            .field(name, request)
            .map_err(contracts::durability::checkpoint_admission::refusal::projected_stop)
    };
    require_projection(&manifest.schemas, select("schemas")?.0, request)?;
    require_projection(&EmptyRows(manifest), select("empty")?.0, request)?;
    let table = shared_region_table(&manifest.roots).ok_or(Refusal::InvalidProjectedMeaning)?;
    require_projection(&table.regions, select("regions")?.0, request)?;
    let mut ordinal = 0;
    let mut refused = None;
    select("roots")?.elements(request, |row| {
        let result = (|| {
            let header = manifest.roots.get(ordinal).ok_or(Refusal::InvalidProjectedMeaning)?;
            let regions = table.indexes.get(ordinal).ok_or(Refusal::InvalidProjectedMeaning)?;
            let mut first = None;
            row.elements(request, |value| { if first.is_none() { first = Some(value); } Ok(()) })
                .map_err(contracts::durability::checkpoint_admission::refusal::projected_stop)?;
            require_projection(&Header {
                commit: header.commit_id, components: Components(&header.recorded_components),
                schema: CanonicalDigestId::new(header.schema_carrier_digest), regions,
            }, first.ok_or(Refusal::InvalidProjectedMeaning)?.0, request)?;
            ordinal += 1;
            Ok(())
        })();
        if let Err(cause) = result {
            refused = Some(cause);
            return Err(contracts::durability::canonical_commit_artifact::borrowed_payload::malformed());
        }
        Ok(())
    }).map_err(|cause| refused.take().unwrap_or(match cause {
        contracts::durability::canonical_commit_artifact::readmission_refusal::RelationalCanonicalCommitArtifactRefusal::Request(cause) => Refusal::Request(cause),
        _ => Refusal::InvalidProjectedMeaning,
    }))?;
    if ordinal != manifest.roots.len() {
        return Err(Refusal::InvalidProjectedMeaning);
    }
    Ok(())
}

fn require_projection(
    value: &impl Serialize,
    actual: &[u8],
    request: &ExecutionRequest<'_, '_>,
) -> Result<
    (),
    contracts::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal,
> {
    use contracts::durability::checkpoint_admission::refusal::RelationalCheckpointAdmissionRefusal as Refusal;
    contracts::durability::data::recovery_stop::account_work(request, actual.len() as u64)
        .map_err(contracts::durability::checkpoint_admission::refusal::native_stop)?;
    let mut offset = 0_usize;
    contracts::durability::artifact_payload_emission::request::named_to(
        &contracts::durability::checkpoint_admission::binary_encoding::BinaryFixedArrays(value),
        |bytes| {
            let end = offset
                .checked_add(bytes.len())
                .filter(|end| *end <= actual.len())
                .ok_or(Refusal::InvalidProjectedMeaning)?;
            if &actual[offset..end] != bytes {
                return Err(Refusal::InvalidProjectedMeaning);
            }
            offset = end;
            Ok(())
        },
        |_| Refusal::InvalidProjectedMeaning,
    )?;
    if offset != actual.len() {
        return Err(Refusal::InvalidProjectedMeaning);
    }
    Ok(())
}
