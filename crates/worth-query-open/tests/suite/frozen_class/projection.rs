use super::*;
use crate::suite::fixture::Ordinal;
use worth_query_decl::WorthProducer;

#[derive(WorthEntity)]
#[worth(name = "catalog.label", disclosed_with = Item, via = item, local_key = Ordinal)]
pub struct Label {
    pub item: EntityRef<Item>,
    pub text: u32,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "catalog.shows", from = Item, to = Label)]
pub struct Shows;

#[derive(WorthProducer)]
#[worth(name = "catalog.render", subject = Item, output = u32, emits(Label, Shows))]
pub struct Render;

worth_program! {
    pub struct Display;
    name: "catalog.display",
    entities: [Item, Label, Section],
    relations: [Shows],
    producers: [Render],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn inspection_omits_emitted_tables_and_links() {
    let program = ProgramDecl::of::<Display>().unwrap();
    let report = program.frozen_members::<Item>().unwrap();
    assert!(report.contains("catalog.section"));
    assert!(!report.contains("catalog.label"));
    assert!(!report.contains("catalog.shows"));
}
