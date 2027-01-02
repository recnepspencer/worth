//! Only settlement can bind a reference in a structural settled row.
use worth_query_decl::lowering::*;
use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "shop.definition", structural)]
pub struct Definition {
    pub number: u64,
}

#[derive(WorthEntity)]
#[worth(name = "shop.root", disclosed_with = Definition)]
pub struct Root {
    pub assembly: EntityRef<Definition>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.step", disclosed_with = Definition)]
pub struct Step {
    pub assembly: EntityRef<Definition>,
    pub position: u64,
}

#[derive(WorthRelation)]
#[worth(name = "shop.target", from = Step, to = Definition, max_out = 1)]
pub struct Target;

#[derive(WorthIndex)]
#[worth(name = "shop.steps", on = Step, ordered(assembly))]
pub struct Steps;

#[derive(WorthSettledRow)]
#[worth(name = "shop.path", key(root, terminal), witnessed_by(path))]
pub struct Path {
    pub root: EntityRef<Root>,
    pub terminal: EntityRef<Definition>,
    pub area: SpatialBox<3>,
}

#[derive(WorthPathProducer)]
#[worth(name = "shop.place", root = Root, start = Root::ASSEMBLY,
    inward = Target, steps = Steps, row = Path, max_depth = 8, reads(Step::POSITION))]
pub struct Place;

#[derive(WorthIndex)]
#[worth(name = "shop.areas", on = Path, spatial(root; area))]
pub struct Areas;

#[derive(WorthSettledRow)]
#[worth(name = "shop.near", key(left, right), witnessed_by(left, right))]
pub struct Near {
    pub left: SettledRef<Path>,
    pub right: SettledRef<Path>,
    pub overlaps: bool,
}

#[derive(WorthPairProducer)]
#[worth(name = "shop.find", left = Areas, right = Areas, row = Near)]
pub struct Find;

#[derive(WorthIndex)]
#[worth(name = "shop.by_left", on = Near, ordered(left))]
pub struct ByLeft;

#[derive(WorthSettledRow)]
#[worth(name = "shop.cluster", key(first, second), witnessed_by(first, second))]
pub struct Cluster {
    pub first: SettledRef<Near>,
    pub second: SettledRef<Near>,
    pub tight: bool,
}

#[derive(WorthPairProducer)]
#[worth(name = "shop.group", left = ByLeft, right = ByLeft, row = Cluster)]
pub struct Group;

#[test]
fn a_structural_path_can_feed_two_levels_of_settled_pairs() {
    worth_program! {
        pub struct Clusters;
        name: "shop.clusters",
        declare: [Definition, Root, Step, Target, Steps, Path, Place, Areas, Near, Find,
                  ByLeft, Cluster, Group],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    ProgramDecl::of::<Clusters>().unwrap();
}

#[derive(WorthIndex)]
#[worth(name = "shop.terminals", on = Path, ordered(terminal))]
pub struct Terminals;

#[derive(WorthSettledRow)]
#[worth(name = "shop.placed_tool", key(path, tool), witnessed_by(path, tool))]
pub struct PlacedTool {
    pub path: SettledRef<Path>,
    pub tool: EntityRef<Step>,
    pub active: bool,
}

#[derive(WorthPairProducer)]
#[worth(name = "shop.tools", left = Terminals, right = Steps, row = PlacedTool)]
pub struct Tools;

#[test]
fn a_structural_pair_can_join_a_settled_path_to_an_entity() {
    worth_program! {
        pub struct ToolsOnPaths;
        name: "shop.tools_on_paths",
        declare: [Definition, Root, Step, Target, Steps, Path, Place, Terminals, PlacedTool, Tools],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    ProgramDecl::of::<ToolsOnPaths>().unwrap();
}

#[derive(WorthProducer)]
#[worth(name = "shop.extent", subject = Step, output = RankedFootprint,
    rank = Step::POSITION, owner = Step::ASSEMBLY, reads(Step::POSITION))]
pub struct Extent;

#[derive(WorthProducer)]
#[worth(name = "shop.stage", subject = Step, output = u64, rank = Step::POSITION,
    owner = Step::ASSEMBLY, footprint = Extent, reads(Step::POSITION))]
pub struct Stage;

#[test]
fn a_structural_stage_can_schedule_from_a_ranked_footprint() {
    let parts = ProgramParts::new()
        .entities(&[Definition::ENTITY, Step::ENTITY])
        .producers(&[Extent::PRODUCER, Stage::PRODUCER]);
    ProgramDecl::assemble("shop.stages", 1, &parts).unwrap();
}

fn refused(parts: ProgramParts, path: &str) {
    let error = ProgramDecl::assemble("shop.rejected", 1, &parts)
        .map(drop)
        .unwrap_err();
    assert_eq!(
        error,
        Error::InvalidDeclaration {
            item: "shop.definition".into(),
            reason: format!("structural class shop.definition -> {path}"),
        }
    );
}

// Vary one payload at a time so a refusal of one field cannot mask another.
macro_rules! refuse_payload {
    ($ty:ty) => {{
        #[derive(WorthSettledRow)]
        #[worth(name = "shop.result", key(left, right), witnessed_by(left, right))]
        pub struct Pair {
            pub left: EntityRef<Step>,
            pub payload: $ty,
            pub right: EntityRef<Step>,
        }

        #[derive(WorthPairProducer)]
        #[worth(name = "shop.compare", left = Steps, right = Steps, row = Pair)]
        pub struct Compare;

        worth_program! {
            pub struct Comparison;
            name: "shop.comparison",
            declare: [Definition, Root, Step, Target, Steps, Path, Place, Pair, Compare],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
        }
        refused(
            Comparison::PARTS,
            "shop.step -> shop.compare -> shop.result: non-structural payload",
        );
    }};
}

#[test]
fn settled_payloads_cannot_supply_their_own_references() {
    refuse_payload!(EntityRef<Step>);
    refuse_payload!(SettledRef<Path>);
    refuse_payload!(Option<SettledRef<Path>>);
}

#[test]
fn a_ranked_footprint_without_a_consuming_stage_is_refused() {
    #[derive(WorthProducer)]
    #[worth(name = "shop.spare", subject = Step, output = RankedFootprint,
        rank = Step::POSITION, owner = Step::ASSEMBLY, reads(Step::POSITION))]
    pub struct Spare;

    let parts = ProgramParts::new()
        .entities(&[Definition::ENTITY, Step::ENTITY])
        .producers(&[Extent::PRODUCER, Stage::PRODUCER, Spare::PRODUCER]);
    refused(
        parts,
        "shop.step -> shop.spare: non-structural producer output",
    );
}

#[test]
fn a_matching_footprint_fingerprint_cannot_admit_a_manual_codec() {
    pub struct Manual(RankedFootprint);

    impl WorthBinaryValue for Manual {
        const FINGERPRINT: TypeFingerprint = RankedFootprint::FINGERPRINT;
        const MIN_WIRE_BYTES: usize = RankedFootprint::MIN_WIRE_BYTES;

        fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
            self.0.encode(out)
        }

        fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
            RankedFootprint::decode(input).map(Self)
        }
    }

    #[derive(WorthProducer)]
    #[worth(name = "shop.manual", subject = Step, output = Manual,
        rank = Step::POSITION, owner = Step::ASSEMBLY, reads(Step::POSITION))]
    pub struct ManualExtent;

    #[derive(WorthProducer)]
    #[worth(name = "shop.stage", subject = Step, output = u64, rank = Step::POSITION,
        owner = Step::ASSEMBLY, footprint = ManualExtent, reads(Step::POSITION))]
    pub struct ManualStage;

    let parts = ProgramParts::new()
        .entities(&[Definition::ENTITY, Step::ENTITY])
        .producers(&[ManualExtent::PRODUCER, ManualStage::PRODUCER]);
    refused(
        parts,
        "shop.step -> shop.manual: non-structural producer output",
    );
}

#[test]
fn settled_references_cannot_be_produced_alone_or_inside_structural_values() {
    #[derive(WorthBinaryValue)]
    #[worth(name = "shop.packet", structural)]
    pub struct Packet<T> {
        pub value: T,
    }

    #[derive(WorthProducer)]
    #[worth(name = "shop.number", subject = Definition, output = Packet<u64>)]
    pub struct Number;
    #[derive(WorthProducer)]
    #[worth(name = "shop.direct", subject = Definition, output = SettledRef<Path>)]
    pub struct Direct;
    #[derive(WorthProducer)]
    #[worth(name = "shop.packet_out", subject = Definition, output = Packet<SettledRef<Path>>)]
    pub struct PacketOut;
    #[derive(WorthProducer)]
    #[worth(name = "shop.list", subject = Definition, output = BoundedVec<SettledRef<Path>, 4>)]
    pub struct List;

    let parts = ProgramParts::new().entities(&[Definition::ENTITY]);
    ProgramDecl::assemble("shop.numbers", 1, &parts.producers(&[Number::PRODUCER])).unwrap();
    for producers in [
        &[Direct::PRODUCER],
        &[PacketOut::PRODUCER],
        &[List::PRODUCER],
    ] {
        refused(
            parts.producers(producers),
            &format!("{}: non-structural producer output", producers[0].name()),
        );
    }
}

#[test]
fn settled_payloads_still_refuse_opaque_text_and_bytes() {
    refuse_payload!(BoundedString<32>);
    refuse_payload!(InlineBytes<32>);
}

#[test]
fn a_pair_cannot_bring_an_ordinary_root_into_a_structural_class() {
    #[derive(WorthEntity)]
    #[worth(name = "shop.ordinary")]
    pub struct OrdinaryRoot {
        pub number: u64,
    }

    #[derive(WorthIndex)]
    #[worth(name = "shop.definitions", on = Definition, ordered(number))]
    pub struct Definitions;
    #[derive(WorthIndex)]
    #[worth(name = "shop.others", on = OrdinaryRoot, ordered(number))]
    pub struct Others;

    #[derive(WorthSettledRow)]
    #[worth(name = "shop.match", key(left, right), witnessed_by(left, right))]
    pub struct Match {
        pub left: EntityRef<Definition>,
        pub right: EntityRef<OrdinaryRoot>,
        pub active: bool,
    }
    #[derive(WorthPairProducer)]
    #[worth(name = "shop.join", left = Definitions, right = Others, row = Match)]
    pub struct Join;

    worth_program! {
        pub struct Mixed;
        name: "shop.mixed",
        declare: [Definition, OrdinaryRoot, Definitions, Others, Match, Join],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    refused(
        Mixed::PARTS,
        "shop.join -> shop.ordinary: non-structural entity",
    );
}
