use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "assembly.container")]
pub struct Container {
    pub size: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "assembly.root")]
pub struct Root {
    #[worth(weak_ref = "expansion root")]
    pub container: EntityRef<Container>,
}

#[derive(WorthSchema)]
#[worth(entity = "assembly.step")]
pub struct Step {
    #[worth(weak_ref = "membership")]
    pub container: EntityRef<Container>,
    pub offset: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(WorthSchema)]
#[worth(relation = "assembly.inner", from = Step, to = Container, max_out = 1)]
pub struct Inner {}

#[derive(WorthManagedIndex)]
#[worth(index = "assembly.members", on = Step, ordered(container))]
pub struct Members;

#[derive(WorthSettledRow)]
#[worth(settled = "assembly.placed_path", key(root, owner), witnessed_by(path))]
pub struct PlacedPath {
    pub root: EntityRef<Root>,
    pub owner: EntityRef<Container>,
    pub pose: i64,
    pub area: SpatialBox<3>,
}

#[derive(WorthMultikeyIndex)]
#[worth(index = "assembly.placed_areas", on = PlacedPath, spatial(root; area))]
pub struct PlacedAreas;

#[derive(WorthPathProducer)]
#[worth(
    paths = "assembly.place", root = Root, start = Root::CONTAINER,
    inward = Inner, steps = Members, row = PlacedPath, max_depth = 64, reads(Step::OFFSET)
)]
pub struct PlacePaths;
worth_program! {
    pub struct Assembly;
    name: "assembly.program", entities: [Container, Root, Step], relations: [Inner],
    indexes: [Members, PlacedAreas], settled: [PlacedPath], path_producers: [PlacePaths],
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
        let parts = worth_query_decl::ProgramParts {
            path_producers: paths,
            ..Assembly::PARTS
        };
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
    let parts = worth_query_decl::ProgramParts {
        settled: &[BAD.row],
        path_producers: &[BAD],
        ..Assembly::PARTS
    };
    let error = ProgramDecl::assemble(Assembly::NAME, 1, &parts).unwrap_err();
    assert!(error.to_string().contains("inward container"), "{error}");
}

#[derive(WorthSchema)]
#[worth(entity = "assembly.placed_path")]
pub struct Impostor {
    pub pose: i64,
}

pub struct OrdinaryIndex;
impl WorthIndex for OrdinaryIndex {
    type On = Impostor;
    const INDEX: IndexDecl = PlacedAreas::INDEX;
}

worth_program! {
    pub struct Forged;
    name: "assembly.program", entities: [Container, Root, Step], relations: [Inner],
    indexes: [Members, OrdinaryIndex], settled: [PlacedPath], path_producers: [PlacePaths],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_entity_with_the_same_name_cannot_claim_a_settled_index() {
    assert!(matches!(
        ProgramDecl::of::<Forged>(),
        Err(Error::InvalidDeclaration { item, .. }) if item == PlacedAreas::INDEX.name()
    ));
}
