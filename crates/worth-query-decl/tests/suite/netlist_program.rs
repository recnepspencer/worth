//! A logic netlist: cells joined by an acyclic drive relation, a placement
//! aspect indexed on a spatial grid, coupled required producers, a
//! merge-only report, volatile probes and blob-backed waveforms.

use std::collections::{BTreeMap, BTreeSet};

use worth_query_decl::{
    worth_program, BlobField, BoundedString, BranchAuthorization, EntityRef, Evaluation, GraphLaw,
    IndexKind, PersistentNameId, RebacPolicy, RecordPlacement, RowScope, SpatialBox, WorthAction,
    WorthBinaryValue, WorthIndex, WorthManagedIndex, WorthMultikeyIndex, WorthNameDiscriminator,
    WorthNameRole, WorthProducer, WorthProgram, WorthRecord, WorthRelation, WorthSchema,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "netlist.pins")]
pub enum PinRole {
    Input = 1,
    Output = 2,
    Clock = 3,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "netlist.pin_slot", role = PinRole)]
pub struct PinSlot {
    pub bus: u16,
    pub bit: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(namespace = "netlist.cell_kind")]
#[repr(u8)]
pub enum CellKind {
    And = 1,
    Or = 2,
    Not = 3,
    Flop = 4,
    Lut { inputs: u8 } = 5,
}

#[derive(WorthSchema)]
#[worth(entity = "netlist.cell")]
pub struct Cell {
    pub kind: CellKind,
    pub name: PersistentNameId,
}

#[derive(WorthRecord)]
#[worth(record = "netlist.cell.placement", aspect_of = Cell)]
pub struct Placement {
    pub footprint: SpatialBox<2>,
    pub layer: u8,
}

#[derive(WorthSchema)]
#[worth(relation = "netlist.drives", from = Cell, to = Cell, acyclic, no_self_edge, max_in = 8)]
pub struct Drives {
    pub pin: PinSlot,
}

#[derive(WorthRecord)]
#[worth(record = "netlist.probe", scope = volatile, key(cell))]
pub struct Probe {
    pub cell: EntityRef<Cell>,
    pub level: bool,
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "netlist.samples")]
pub struct Samples {
    pub bits: Vec<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "netlist.waveform")]
pub struct Waveform {
    pub cell: EntityRef<Cell>,
    pub samples: BlobField<Samples>,
    pub tags: BTreeSet<BoundedString<16>>,
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "netlist.levels")]
pub struct Levels {
    pub depth: BTreeMap<EntityRef<Cell>, u32>,
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "netlist.slack", version = 2)]
pub struct Slack {
    pub worst_picos: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "netlist.levels", evaluation = fresh, output = Levels, reads(Cell, Drives), memo(Cell::KIND), required, coupled(TimingSlack))]
pub struct LogicLevels;

#[derive(WorthProducer)]
#[worth(producer = "netlist.slack", evaluation = history_dependent, output = Slack, reads(Cell, Drives), required, coupled(LogicLevels))]
pub struct TimingSlack;

#[derive(WorthProducer)]
#[worth(producer = "netlist.merge_report", evaluation = merge_only, output = Slack, reads(Cell))]
pub struct MergeReport;

#[derive(WorthMultikeyIndex)]
#[worth(index = "netlist.placement_grid", on = Placement, spatial(footprint), levels = 12)]
pub struct PlacementGrid;

#[derive(WorthMultikeyIndex)]
#[worth(index = "netlist.waveform_tags", on = Waveform, each(tags))]
pub struct WaveformTags;

#[derive(WorthManagedIndex)]
#[worth(index = "netlist.waveforms_by_cell", on = Waveform, ordered(cell))]
pub struct WaveformsByCell;

#[derive(WorthAction)]
#[worth(action = "netlist.place", writes(Placement))]
pub struct Place {
    pub cell: EntityRef<Cell>,
    pub footprint: SpatialBox<2>,
}

worth_program! {
    pub struct Netlist;
    name: "netlist.core",
    entities: [Cell, Waveform],
    records: [Placement, Probe],
    relations: [Drives],
    actions: [Place],
    producers: [LogicLevels, TimingSlack, MergeReport],
    indexes: [PlacementGrid, WaveformTags, WaveformsByCell],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn netlist_program_assembles_with_relations_aspects_and_volatile_records() {
    let program = Netlist::declaration().expect("the netlist assembles");
    assert!(program.schema("netlist.drives").is_some());
    assert!(program.schema("netlist.cell.placement").is_some());
    assert!(matches!(
        Probe::RECORD.placement(),
        RecordPlacement::Keyed {
            scope: RowScope::Volatile,
            ..
        }
    ));
    let drives = Drives::RELATION;
    assert_eq!(
        (drives.from(), drives.to()),
        ("netlist.cell", "netlist.cell")
    );
    assert!(drives.has(GraphLaw::Acyclic) && drives.has(GraphLaw::NoSelfEdge));
    assert!(drives.graph_laws().contains(&GraphLaw::Cardinality {
        max_out: None,
        max_in: Some(8)
    }));
}

#[test]
fn netlist_producers_declare_evaluation_memo_and_coupled_required_outputs() {
    let levels = LogicLevels::PRODUCER;
    assert_eq!(levels.evaluation(), Evaluation::Fresh);
    assert!(levels.is_required());
    assert_eq!(levels.coupled_with(), ["netlist.slack"]);
    assert_eq!(
        levels.memo_footprint().map(|memo| memo.fields().len()),
        Some(1)
    );
    assert_eq!(
        TimingSlack::PRODUCER.evaluation(),
        Evaluation::HistoryDependent
    );
    assert_eq!(TimingSlack::PRODUCER.coupled_with(), ["netlist.levels"]);
    assert_eq!(MergeReport::PRODUCER.evaluation(), Evaluation::MergeOnly);
    assert_ne!(
        Slack::FINGERPRINT.wire_tag(),
        Levels::FINGERPRINT.wire_tag()
    );
    assert_eq!(Slack::FINGERPRINT.version(), 2);
}

#[test]
fn netlist_indexes_cover_spatial_set_and_ordered_keys() {
    assert!(matches!(
        PlacementGrid::INDEX.kind(),
        IndexKind::Spatial {
            field: 0,
            levels: 12
        }
    ));
    assert_eq!(PlacementGrid::INDEX.on(), "netlist.cell.placement");
    assert!(matches!(
        WaveformTags::INDEX.kind(),
        IndexKind::Each { field: 2, .. }
    ));
    assert!(matches!(
        WaveformsByCell::INDEX.kind(),
        IndexKind::Ordered { fields: [0] }
    ));
    assert_eq!(PinRole::ROLES, [(1, "Input"), (2, "Output"), (3, "Clock")]);
    assert_eq!(
        PinRole::from_tag(PinRole::Clock.tag()),
        Some(PinRole::Clock)
    );
    assert_eq!(PinRole::from_tag(9), None);
}
