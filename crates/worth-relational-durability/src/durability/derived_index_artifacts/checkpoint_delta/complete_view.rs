//! Request-funded format-3 emission over original generation owners, never a delta.
use super::super::funding::IndexCheckpointWork;
use super::*;
use worth_relational_contracts::internal_port::durability::data::recovery_stop::RelationalRecoveryStop as Stop;
use worth_relational_contracts::internal_port::indexes::data::basis_checkpoint::IndexBasisCheckpoint;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_image::IndexArray;
use worth_relational_indexes::internal_port::runtime::state::subsystems::indexing::checkpoint_image::issued_branches::IssuedBranchCarriage;
use serde::ser::{SerializeSeq, SerializeStruct, Serializer};
use worth_execution::ExecutionRequest;

/// The Complete writer's borrowed wire twin of [`DerivedIndexCheckpointArtifacts`].
///
/// Every generation is its own full row, so the reader needs no base. A basis
/// row is emitted only when the writer retains the root image that proves it.
/// Both are emitted only as `carriage` carries them for the issued branches.
pub(crate) struct CompleteIndexCheckpointView<'a> {
    generations: &'a [Arc<DerivedIndexGeneration>],
    carriage: &'a IssuedBranchCarriage<'a>,
    encoded: IndexArray<(IndexArray<u8>, [u8; 32])>,
    bases: &'a [IndexBasisCheckpoint],
    retained: &'a dyn Fn(&IndexBasisCheckpoint) -> bool,
    retained_count: usize,
}

impl<'a> CompleteIndexCheckpointView<'a> {
    /// `generations` ascend by `(index, generation)`.
    pub(crate) fn capture(
        generations: &'a [Arc<DerivedIndexGeneration>],
        carriage: &'a IssuedBranchCarriage<'a>,
        bases: &'a [IndexBasisCheckpoint],
        retained: &'a dyn Fn(&IndexBasisCheckpoint) -> bool,
        request: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, Stop> {
        IndexCheckpointWork::with_request(request, |work| {
            Self::capture_funded(generations, carriage, bases, retained, work)
        })
    }
    fn capture_funded(
        generations: &'a [Arc<DerivedIndexGeneration>],
        carriage: &'a IssuedBranchCarriage<'a>,
        bases: &'a [IndexBasisCheckpoint],
        retained: &'a dyn Fn(&IndexBasisCheckpoint) -> bool,
        work: &IndexCheckpointWork<'_>,
    ) -> Result<Self, Stop> {
        let mut carried = 0_usize;
        for generation in generations {
            work.consult()?;
            if carriage.carries_generation(generation) {
                carried += 1;
            }
        }
        let mut encoded = work.array(carried)?;
        for generation in carried_generations(generations, carriage) {
            let entries = work.encode_named(&generation.entries)?;
            let header = work.encode_named(&CheckpointDigestHeader::from_generation(generation))?;
            for _ in entries.chunks(64 * 1024) {
                work.consult()?;
            }
            let digest = digest_bytes(&header, &entries)?;
            encoded.push((entries, digest))?;
        }
        let mut retained_count = 0_usize;
        for basis in bases {
            work.consult()?;
            if emits_basis(basis, generations, carriage, retained) {
                retained_count += 1;
            }
        }
        Ok(Self {
            generations,
            carriage,
            encoded: encoded.seal()?,
            bases,
            retained,
            retained_count,
        })
    }
}

impl Serialize for CompleteIndexCheckpointView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut row = serializer.serialize_struct("DerivedIndexCheckpointArtifacts", 4)?;
        row.serialize_field(
            "format_version",
            &DerivedIndexCheckpointArtifacts::FORMAT_VERSION,
        )?;
        row.serialize_field("generation_ids", &Identities(self))?;
        row.serialize_field("generations", &Rows(self))?;
        row.serialize_field("bases", &RetainedBases(self))?;
        row.end()
    }
}

/// The carried generations, in roster order.
fn carried_generations<'a>(
    generations: &'a [Arc<DerivedIndexGeneration>],
    carriage: &'a IssuedBranchCarriage<'_>,
) -> impl Iterator<Item = &'a Arc<DerivedIndexGeneration>> {
    generations
        .iter()
        .filter(|generation| carriage.carries_generation(generation))
}
/// A basis row needs its retained root image and every binding carried.
fn emits_basis(
    basis: &IndexBasisCheckpoint,
    generations: &[Arc<DerivedIndexGeneration>],
    carriage: &IssuedBranchCarriage<'_>,
    retained: &dyn Fn(&IndexBasisCheckpoint) -> bool,
) -> bool {
    retained(basis) && carriage.carries_basis(basis, generations)
}

struct Identities<'a, 'b>(&'a CompleteIndexCheckpointView<'b>);
impl Serialize for Identities<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // One encoded row per carried generation: the length is exact.
        let mut ids = serializer.serialize_seq(Some(self.0.encoded.len()))?;
        for generation in carried_generations(self.0.generations, self.0.carriage) {
            ids.serialize_element(&generation.generation_id)?;
        }
        ids.end()
    }
}

struct Rows<'a, 'b>(&'a CompleteIndexCheckpointView<'b>);
impl Serialize for Rows<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut rows = serializer.serialize_seq(Some(self.0.encoded.len()))?;
        let carried = carried_generations(self.0.generations, self.0.carriage);
        for (generation, (entries, digest)) in carried.zip(self.0.encoded.iter()) {
            rows.serialize_element(&Row {
                generation,
                entries,
                digest,
            })?;
        }
        rows.end()
    }
}

struct RetainedBases<'a, 'b>(&'a CompleteIndexCheckpointView<'b>);
impl Serialize for RetainedBases<'_, '_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut rows = serializer.serialize_seq(Some(self.0.retained_count))?;
        let view = self.0;
        for basis in view
            .bases
            .iter()
            .filter(|basis| emits_basis(basis, view.generations, view.carriage, view.retained))
        {
            rows.serialize_element(basis)?;
        }
        rows.end()
    }
}

/// Field names and order are those of the derived [`CheckpointGeneration`] row.
struct Row<'a> {
    generation: &'a DerivedIndexGeneration,
    entries: &'a [u8],
    digest: &'a [u8; 32],
}
impl Serialize for Row<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let generation = self.generation;
        let mut row = serializer.serialize_struct("CheckpointGeneration", 13)?;
        row.serialize_field("generation_id", &generation.generation_id)?;
        row.serialize_field("index_id", &generation.index_id)?;
        row.serialize_field("source_commit_id", &generation.source_commit_id)?;
        row.serialize_field("source_branch_id", &generation.source_branch_id)?;
        row.serialize_field(
            "applicability_branch_id",
            &generation.applicability.branch_id,
        )?;
        row.serialize_field("version_id", &generation.applicability.version_id)?;
        row.serialize_field("schema_version", &generation.applicability.schema_version)?;
        row.serialize_field("status", &generation.status)?;
        row.serialize_field("base_generation_id", &None::<DerivedIndexGenerationId>)?;
        row.serialize_field("shared_prefix_bytes", &0_u64)?;
        row.serialize_field("shared_suffix_bytes", &0_u64)?;
        row.serialize_field("changed_bytes", self.entries)?;
        row.serialize_field("full_digest", self.digest)?;
        row.end()
    }
}

#[cfg(test)]
pub mod tests;
