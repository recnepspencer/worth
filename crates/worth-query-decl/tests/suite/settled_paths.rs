use worth_query_decl::lowering::WitnessedProducer;
use worth_query_decl::lowering::*;
use worth_query_decl::lowering::{IndexDecl, JoinEnd, PathDecl, SettledDecl, SettledKey};
use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "assembly.container")]
pub struct Container {
    pub size: i64,
}

#[derive(WorthEntity)]
#[worth(name = "assembly.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
}

#[derive(WorthEntity)]
#[worth(name = "assembly.step")]
pub struct Step {
    #[worth(weak_ref = "membership")]
    pub container: EntityRef<Container>,
    pub offset: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "assembly.inner", from = Step, to = Container, max_out = 1)]
pub struct Inner {}

#[derive(WorthIndex)]
#[worth(name = "assembly.members", on = Step, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(name = "assembly.placed_path", key(root, owner), witnessed_by(path))]
pub struct PlacedPath {
    pub root: EntityRef<Root>,
    pub owner: EntityRef<Container>,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthIndex)]
#[worth(name = "assembly.placed_areas", on = PlacedPath, spatial(root; area))]
pub struct PlacedAreas;

#[derive(WorthPathProducer)]
#[worth(
    name = "assembly.place", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, reads(Step::OFFSET)
)]
pub struct PlacePaths;
worth_program! {
    pub struct Assembly;
    name: "assembly.program",


    declare: [Members, PlacedAreas, Container, Root, Step, PlacedPath, PlacePaths, Inner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn path_rows_join_by_their_disclosed_reference_and_partition_by_root() {
    fn end<T: JoinEnd<Ref = R>, R>() {}
    end::<Step, EntityRef<Step>>();
    end::<PlacedPath, SettledRef<PlacedPath>>();
    let program = ProgramDecl::of::<Assembly>().unwrap();
    assert_eq!(
        program.parts().settled[0].key(),
        SettledKey::Path {
            root: 0,
            terminal: Some(1)
        }
    );
    assert_eq!(
        program.schema(PlacedPath::ROW_NAME).unwrap().fields().len(),
        4
    );
}

#[test]
fn path_declarations_reject_excess_depth_and_restricted_inputs() {
    const RESTRICTED: &[PathDecl] = &[PlacePaths::PATHS.reads(&[Step::COST.id()])];
    const DEEP: &[PathDecl] = &[PathDecl::new::<PlacePaths, Inner, _>(Root::CONTAINER, 65)];
    for paths in [DEEP, RESTRICTED] {
        let parts = Assembly::PARTS.path_producers(paths);
        assert!(matches!(
            ProgramDecl::assemble(Assembly::NAME, 1, &parts),
            Err(Error::InvalidDeclaration { item, .. }) if item == PlacePaths::NAME
        ));
    }
}

#[test]
fn the_terminal_must_reference_the_inward_target() {
    const BAD: PathDecl = {
        let mut path = PlacePaths::PATHS;
        path.row = SettledDecl::path(*path.row.layout(), 0, Some(2));
        path
    };
    let parts = Assembly::PARTS.settled(&[BAD.row]).path_producers(&[BAD]);
    let error = ProgramDecl::assemble(Assembly::NAME, 1, &parts).unwrap_err();
    assert!(error.to_string().contains("inward container"), "{error}");
}

#[derive(WorthEntity)]
#[worth(name = "assembly.placed_path")]
pub struct Impostor {
    pub pose: i64,
}

pub struct OrdinaryIndex;
impl WorthIndex for OrdinaryIndex {
    type On = Impostor;
    type Probe = worth_query_decl::lowering::NoProbe;
    const INDEX: IndexDecl = PlacedAreas::INDEX;
    fn lower_probe(probe: Self::Probe) -> Result<worth_query_decl::lowering::RawIndexProbe, Error> {
        match probe {}
    }
}
impl worth_query_decl::__macro::WorthDeclaration for OrdinaryIndex {
    type Kind = worth_query_decl::lowering::Index;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Index(<Self as WorthIndex>::INDEX);
}

worth_program! {
    pub struct Forged;
    name: "assembly.program",


    declare: [Members, OrdinaryIndex, Container, Root, Step, PlacedPath, PlacePaths, Inner],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_entity_with_the_same_name_cannot_claim_a_settled_index() {
    assert!(matches!(
        ProgramDecl::of::<Forged>(),
        Err(Error::InvalidDeclaration { item, .. }) if item == PlacedAreas::INDEX.name()
    ));
}
