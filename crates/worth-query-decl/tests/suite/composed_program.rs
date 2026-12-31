//! The application owns neither domain. It can also name their declarations
//! directly in a flat program, even alongside the generic part listings.
use part_assembly::{Assembly, Clearance, Fits, Positive, Seat};
use part_model::{Body, ByVolume, Model};
use worth_query_decl::{
    lowering::ProgramScope, worth_program, BranchAuthorization, Contains, Declares, Entity, Error,
    Index, Producer, ProgramDecl, RebacPolicy, Relation, Rule, WorthEntity, WorthProgram,
};

#[derive(WorthEntity)]
#[worth(name = "cad.project")]
pub struct Project {
    pub revision: u32,
}

worth_program! {
    pub struct Cad;
    name: "cad.app",
    parts: [Model, Assembly],
    entities: [Project],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct Flat;
    name: "cad.app",
    entities: [Body, Seat, Project],
    relations: [Fits],
    recipes: [Clearance],
    indexes: [ByVolume],
    rules: [Positive],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn composing_foreign_parts_and_direct_items_matches_flat_lowering() {
    fn domains<P: Contains<Model> + Contains<Assembly>>() {
        fn reads<P: Declares<Entity, Body> + Declares<Producer, Clearance>>() {}
        reads::<P>();
    }
    domains::<Cad>();
    fn lower<P>() -> ProgramDecl
    where
        P: WorthProgram
            + Declares<Entity, Body>
            + Declares<Entity, Seat>
            + Declares<Entity, Project>,
        P: Declares<Relation, Fits> + Declares<Producer, Clearance> + Declares<Index, ByVolume>,
        P: Declares<Rule, Positive>,
    {
        ProgramDecl::of::<P>().unwrap()
    }
    let cad = lower::<Cad>();
    let flat = lower::<Flat>();
    let (a, b) = (cad.parts(), flat.parts());
    assert_eq!(a.entities, b.entities);
    assert_eq!(a.relations, b.relations);
    assert_eq!(a.producers, b.producers);
    assert_eq!(a.indexes, b.indexes);
    assert_eq!(a.rules.len(), 1);
    assert_eq!(a.rules[0].name(), b.rules[0].name());
    cad.installs::<Flat>().unwrap();
    flat.installs::<Cad>().unwrap();
}

#[test]
fn installation_checks_declarations_owned_by_imported_parts() {
    let direct = ProgramDecl::assemble(Cad::NAME, Cad::VERSION, &Cad::OWN).unwrap();
    assert!(matches!(
        direct.installs::<Cad>(),
        Err(Error::InvalidDeclaration { item, reason })
            if item == "cad.body" && reason.contains("does not install")
    ));
}
