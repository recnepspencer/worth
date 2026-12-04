//! The history member after a local edit: the base member's rows copied
//! verbatim (prefixes into older members included), each edited row extended
//! by the versions its edit superseded, and an empty row for every physical
//! row the edit created. Its direct bases are the base member's. The overlay
//! keeps only that recipe: the member is rebuilt from the durable base.
use super::source::{DerivedMember, OverlayMember};
use super::sparse_read::read_member;
use super::*;
use worth_relational_storage::internal_port::storage::data::history_member_directory::{
    RelationalCheckpointHistoryDependency, RelationalHistoryMemberDirectory,
};
use worth_relational_storage::internal_port::storage::data::partition_checkpoint_image::{
    VersionedEntityMetadataImage, VersionedRelationMetadataImage,
};
use worth_relational_storage::internal_port::storage::residency::region_image::history_incidence::HistoryIncidence;

type Superseded<T> = Vec<(u64, Vec<T>)>;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub(super) struct SupersededRows {
    pub(super) entities: Superseded<VersionedEntityMetadataImage>,
    pub(super) relations: Superseded<VersionedRelationMetadataImage>,
}

impl SupersededRows {
    pub(super) fn append(&mut self, other: &mut Self) {
        self.entities.append(&mut other.entities);
        self.relations.append(&mut other.relations);
    }
}

pub(super) struct HistoryEdit {
    pub(super) superseded: SupersededRows,
    pub(super) created: (usize, usize),
    pub(super) incidence: HistoryIncidence,
}

type Source = Arc<dyn worth_relational_storage::internal_port::durability::medium::cold_source::RelationalDurableColdSource>;
type Locator =
    worth_relational_storage::internal_port::durability::medium::RelationalDurableMemberLocator;

pub(super) struct EditedHistory {
    pub(super) member: (Locator, OverlayMember),
    pub(super) directory: Arc<RelationalHistoryMemberDirectory>,
}

/// How a base history member becomes the edited one.
#[derive(Debug)]
struct HistoryRecipe {
    base: Locator,
    partition_id:
        worth_relational_contracts::internal_port::identity::data::primitives::PartitionId,
    schema_carrier_digest: [u8; 32],
    rows: (usize, usize),
    superseded: SupersededRows,
    created: (usize, usize),
    incidence: HistoryIncidence,
    resident: u64,
}

impl HistoryRecipe {
    /// The edited image from the base member's bytes.
    fn apply(
        &self,
        lane: &ReconstructionLane<'_>,
        bytes: &[u8],
    ) -> Result<RegionHistoryImage, Cause> {
        let frame = RelationalRegionImage::decode(
            lane,
            &mut |_, _| Ok(()),
            bytes,
            self.base,
            self.partition_id,
            self.schema_carrier_digest,
            RelationalRegionImageKind::History,
        )?;
        let mut image: RegionHistoryImage =
            rmp_serde::from_slice(frame.payload).map_err(|_| Cause::Damaged)?;
        if (image.entities.len(), image.relations.len()) != self.rows {
            return Err(Cause::IntegrityMismatch);
        }
        extend_rows(
            &mut image.entities,
            self.created.0,
            &self.superseded.entities,
        )?;
        extend_rows(
            &mut image.relations,
            self.created.1,
            &self.superseded.relations,
        )?;
        self.incidence.apply(&mut image)?;
        Ok(image)
    }

    fn encode(
        &self,
        lane: &ReconstructionLane<'_>,
        image: &RegionHistoryImage,
    ) -> Result<(Locator, Vec<u8>), Cause> {
        RelationalRegionImage::encode(
            lane,
            &mut |_, _| Ok(()),
            self.partition_id,
            self.schema_carrier_digest,
            RelationalRegionImageKind::History,
            image,
        )
    }
}

fn extend_rows<T: Clone>(
    rows: &mut Vec<RegionHistoryRow<T>>,
    created: usize,
    superseded: &Superseded<T>,
) -> Result<(), Cause> {
    // The carried edits may supersede a row created after the durable base.
    rows.extend((0..created).map(|_| RegionHistoryRow {
        prefix: None,
        earlier: Vec::new(),
    }));
    for (row, versions) in superseded {
        usize::try_from(*row)
            .ok()
            .and_then(|row| rows.get_mut(row))
            .ok_or(Cause::Damaged)?
            .earlier
            .extend(versions.iter().cloned());
    }
    Ok(())
}

impl DerivedMember for HistoryRecipe {
    fn materialize(&self, base: &Source, locator: Locator) -> Result<Vec<u8>, Cause> {
        let bytes = base.read_member(self.base, self.base.length)?;
        ReconstructionLane::enter_reconstruction(|lane| {
            let (sealed, bytes) = self.encode(lane, &self.apply(lane, &bytes)?)?;
            (sealed == locator)
                .then_some(bytes)
                .ok_or(Cause::IntegrityMismatch)
        })
    }
    fn resident_bytes(&self) -> u64 {
        self.resident
    }
    fn bases(&self) -> Vec<Locator> {
        vec![self.base]
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

pub(super) fn edit(
    lane: &ReconstructionLane<'_>,
    cold: &RelationalColdRegion,
    source: &Source,
    edit: HistoryEdit,
    previous: Option<&OverlayMember>,
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    limit: u64,
) -> Result<EditedHistory, Failure> {
    let damaged = |cause| Failure::from(unavailable(cold, cause));
    let resident = rmp_serde::to_vec(&(&edit.superseded, &edit.incidence))
        .map_err(|_| damaged(Cause::Damaged))?
        .len() as u64;
    // A base member that is itself a recipe composes: the new recipe still
    // rebuilds from the durable member the earlier one did.
    let earlier = previous.and_then(|member| match member {
        OverlayMember::Derived(recipe) => recipe.as_any().downcast_ref::<HistoryRecipe>(),
        OverlayMember::Bytes(_) => None,
    });
    let mut superseded = earlier
        .map(|earlier| earlier.superseded.clone())
        .unwrap_or_default();
    let mut edit = edit;
    superseded.append(&mut edit.superseded);
    let mut incidence = earlier
        .map(|earlier| earlier.incidence.clone())
        .unwrap_or_default();
    incidence.extend(edit.incidence);
    let (earlier_entities, earlier_relations) = earlier.map_or((0, 0), |earlier| earlier.created);
    let recipe = HistoryRecipe {
        base: earlier.map_or(cold.history, |earlier| earlier.base),
        partition_id: cold.partition_id,
        schema_carrier_digest: cold.schema_carrier_digest,
        rows: earlier.map_or((cold.entity_slots, cold.relation_slots), |earlier| {
            earlier.rows
        }),
        superseded,
        created: (
            earlier_entities + edit.created.0,
            earlier_relations + edit.created.1,
        ),
        incidence,
        resident: resident
            + earlier.map_or(0, |earlier| earlier.resident)
            + std::mem::size_of::<HistoryRecipe>() as u64,
    };
    let bytes = read_member(cold, source, recipe.base, execution, limit)?;
    funding::work(execution, bytes.len() as u64)?;
    let image = recipe.apply(lane, &bytes).map_err(damaged)?;
    let bases = image.direct_bases(lane);
    let (locator, encoded) = recipe.encode(lane, &image).map_err(damaged)?;
    funding::work(execution, encoded.len() as u64)?;
    let inherited = cold.history_members.members(cold.history);
    let mut declarations = cold
        .history_members
        .declarations_for(&inherited)
        .into_iter()
        .filter(|declaration| declaration.member != cold.history)
        .collect::<Vec<_>>();
    if !bases.is_empty() {
        declarations.push(RelationalCheckpointHistoryDependency {
            member: locator,
            bases,
        });
        declarations.sort_by_key(|declaration| declaration.member);
    }
    let directory = RelationalHistoryMemberDirectory::readmit(lane, &declarations, [locator])
        .map_err(damaged)?;
    Ok(EditedHistory {
        member: (locator, OverlayMember::Derived(Arc::new(recipe))),
        directory: Arc::new(directory),
    })
}
