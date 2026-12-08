use worth_foundational::{
    prepare_canonical_basis_sequence, CanonicalBasisConstructionDenial, CanonicalBasisDomain,
    CanonicalBasisEntry, CanonicalBasisEntryKind, CanonicalBasisLocus, CanonicalBasisReadyArtifact,
    CanonicalBasisValue, CanonicalIntegerWidth, CanonicalizationRuleVersion,
};
use worth_proof::TransitionOutcome;

use worth_store_physical_format::{CurrentPhysicalRecordPlacement, RecordFreeSpaceRegion};

use super::RecordTopology;

const DOMAIN: CanonicalBasisDomain = CanonicalBasisDomain::Future("store.physical.record-topology");
const FIELD: CanonicalBasisEntryKind = CanonicalBasisEntryKind::Field;

pub type RecordTopologyBasisOutcome =
    TransitionOutcome<CanonicalBasisReadyArtifact, CanonicalBasisConstructionDenial>;

pub fn lower_observed_record_topology(walk: &RecordTopology) -> RecordTopologyBasisOutcome {
    let mut entries = root_entries(walk);
    let mut placements = walk.placements().to_vec();
    placements.sort_unstable_by_key(placement_order);
    for placement in placements {
        append_placement(&mut entries, placement);
    }
    let mut segment_pages = walk.segment_pages().to_vec();
    segment_pages
        .sort_unstable_by_key(|page| (page.page_cell().segment_id().get(), page.page().get()));
    for page in segment_pages {
        let prefix = format!(
            "segment.{}.page.{}",
            page.page_cell().segment_id().get(),
            page.page().get()
        );
        entries.extend([
            unsigned(format!("{prefix}.page_generation"), page.page_generation()),
            unsigned(format!("{prefix}.data_generation"), page.data_generation()),
            unsigned(
                format!("{prefix}.data_page_count"),
                u64::from(page.data_page_count()),
            ),
            unsigned(
                format!("{prefix}.frame_index"),
                u64::from(page.frame_index()),
            ),
        ]);
    }
    for free in walk.free_space() {
        let (first, count) = match free.region() {
            RecordFreeSpaceRegion::Inline(frontier) => {
                (frontier.first_unallocated(), frontier.unallocated_count())
            }
            RecordFreeSpaceRegion::Arena(range) => (range.offset(), range.length()),
        };
        let prefix = format!("free.{}.{}.{first}", free.class() as u8, free.owner());
        entries.extend([
            unsigned(format!("{prefix}.first_unallocated"), first),
            unsigned(format!("{prefix}.unallocated_count"), count),
            unsigned(format!("{prefix}.generation"), free.generation()),
        ]);
    }
    prepare_canonical_basis_sequence(
        CanonicalizationRuleVersion::new("store.physical.record-topology.v2").unwrap(),
        DOMAIN,
        entries,
    )
}

fn root_entries(walk: &RecordTopology) -> Vec<CanonicalBasisEntry> {
    vec![
        entry(
            "store.identity",
            CanonicalBasisValue::UuidBytes(walk.manifest.store.bytes()),
        ),
        entry(
            "format.identity",
            CanonicalBasisValue::ExactText(
                hex(&walk.manifest.format.canonical_identity_bytes()).into(),
            ),
        ),
        unsigned("root.generation", walk.root_generation()),
        unsigned("root.tree_identity", walk.manifest.root.tree_identity()),
        unsigned("root.node_capacity", u64::from(walk.node_capacity())),
        unsigned(
            "root.routing_level",
            walk.routing_level().map_or(0, u64::from),
        ),
    ]
}

fn append_placement(
    entries: &mut Vec<CanonicalBasisEntry>,
    placement: CurrentPhysicalRecordPlacement,
) {
    let fields = PlacementFields::from(placement);
    let prefix = format!(
        "record.{}.{}",
        hex(&fields.allocation_epoch),
        fields.ordinal
    );
    entries.extend([
        unsigned(format!("{prefix}.class"), fields.class),
        unsigned(format!("{prefix}.owner"), fields.owner),
        unsigned(format!("{prefix}.secondary"), fields.secondary),
        unsigned(
            format!("{prefix}.owner_generation"),
            fields.owner_generation,
        ),
        unsigned(
            format!("{prefix}.secondary_generation"),
            fields.secondary_generation,
        ),
        unsigned(format!("{prefix}.slot_generation"), fields.slot_generation),
        unsigned(format!("{prefix}.capacity"), fields.capacity),
        unsigned(format!("{prefix}.payload_bytes"), fields.payload_bytes),
    ]);
    if let CurrentPhysicalRecordPlacement::Extent(placement) = placement {
        let range = placement.arena_range();
        entries.extend([
            unsigned(format!("{prefix}.arena"), range.arena().get()),
            unsigned(format!("{prefix}.arena_offset"), range.offset()),
            unsigned(format!("{prefix}.arena_length"), range.length()),
        ]);
    }
}

struct PlacementFields {
    allocation_epoch: [u8; 16],
    ordinal: u64,
    class: u64,
    owner: u64,
    secondary: u64,
    owner_generation: u64,
    secondary_generation: u64,
    slot_generation: u64,
    capacity: u64,
    payload_bytes: u64,
}

impl From<CurrentPhysicalRecordPlacement> for PlacementFields {
    fn from(placement: CurrentPhysicalRecordPlacement) -> Self {
        match placement {
            CurrentPhysicalRecordPlacement::Inline(placement) => Self {
                allocation_epoch: placement.record().allocation_epoch(),
                ordinal: placement.record().ordinal(),
                class: 1,
                owner: placement.segment().get(),
                secondary: placement.page().get(),
                owner_generation: placement.segment_generation(),
                secondary_generation: placement.page_generation(),
                slot_generation: placement.slot_generation(),
                capacity: u64::from(placement.segment_page_capacity()),
                payload_bytes: placement.payload_bytes(),
            },
            CurrentPhysicalRecordPlacement::Extent(placement) => Self {
                allocation_epoch: placement.record().allocation_epoch(),
                ordinal: placement.record().ordinal(),
                class: 2,
                owner: placement.extent().get(),
                secondary: 0,
                owner_generation: placement.extent_generation(),
                secondary_generation: 0,
                slot_generation: 0,
                capacity: 0,
                payload_bytes: placement.payload_bytes(),
            },
        }
    }
}

fn placement_order(placement: &CurrentPhysicalRecordPlacement) -> ([u8; 16], u64) {
    let record = placement.record();
    (record.allocation_epoch(), record.ordinal())
}

fn unsigned(locus: impl Into<String>, value: u64) -> CanonicalBasisEntry {
    entry(
        locus,
        CanonicalBasisValue::UnsignedInteger {
            width: CanonicalIntegerWidth::Bits64,
            value: u128::from(value),
        },
    )
}

fn entry(locus: impl Into<String>, value: CanonicalBasisValue) -> CanonicalBasisEntry {
    CanonicalBasisEntry::new(
        DOMAIN,
        CanonicalBasisLocus::Named(locus.into().into()),
        FIELD,
        value,
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
