//! A relation's `target_ability` and an action's `requires` name any
//! built-in or declared domain ability, and assembly refuses an undeclared
//! one; a relation linking by a target ability declares no law reaching
//! past the link: no symmetric edge, no cascade, no owning edge, no
//! identified edge and no co-disclosure class at either end.

use worth_query_decl::{
    lowering::ActionDecl, lowering::ActionWrite, lowering::DeleteRule, lowering::GraphLaw,
    lowering::ProgramParts, lowering::RelationDecl, worth_program, Ability, BoundedString,
    BranchAuthorization, EntityDecl, EntityRef, Error, ProgramDecl, RebacPolicy, WorthAbilities,
    WorthAction, WorthEntity, WorthRelation,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "shop.abilities")]
pub enum ShopAbility {
    Link,
    ApprovePo,
}

#[derive(WorthEntity)]
#[worth(name = "shop.work_order")]
pub struct WorkOrder {
    pub title: BoundedString<32>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.catalog_part")]
pub struct CatalogPart {
    pub name: BoundedString<32>,
}

/// A catalog note is disclosed with its part.
#[derive(WorthEntity)]
#[worth(name = "shop.part_note", disclosed_with = CatalogPart)]
pub struct PartNote {
    pub part: EntityRef<CatalogPart>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "shop.uses", from = WorkOrder, to = CatalogPart, on_delete = detach, target_ability = ShopAbility::Link)]
pub struct Uses;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "shop.reads", from = WorkOrder, to = CatalogPart, target_ability = Ability::Read)]
pub struct Reads;

#[derive(WorthAction)]
#[worth(name = "shop.approve_po", writes(WorkOrder), requires = ShopAbility::ApprovePo)]
pub struct ApprovePo {}

#[derive(WorthAction)]
#[worth(name = "shop.review", writes(WorkOrder), requires = Approve)]
pub struct Review {}

worth_program! {
    pub struct Shop;
    name: "shop.floor",
    entities: [WorkOrder, CatalogPart],
    relations: [Uses, Reads],
    actions: [ApprovePo, Review],
    abilities: [ShopAbility],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn target_ability_and_requires_lower_any_built_in_or_declared_ability() {
    assert!(ProgramDecl::of::<Shop>().is_ok());
    assert_eq!(
        Uses::RELATION.target_ability(),
        Some(ShopAbility::Link.ability())
    );
    assert_eq!(Reads::RELATION.target_ability(), Some(Ability::Read));
    assert_eq!(
        ApprovePo::ACTION.required_ability(),
        Some(ShopAbility::ApprovePo.ability())
    );
    assert_eq!(Review::ACTION.required_ability(), Some(Ability::Approve));
}

const ENDPOINTS: &[EntityDecl] = &[WorkOrder::ENTITY, CatalogPart::ENTITY];

fn assembled(
    entities: &'static [EntityDecl],
    relations: &'static [RelationDecl],
) -> Result<ProgramDecl, Error> {
    let parts = ProgramParts {
        entities,
        relations,
        abilities: &[ShopAbility::ABILITIES],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("shop.refused", 1, &parts)
}

fn refusal(entities: &'static [EntityDecl], relations: &'static [RelationDecl]) -> String {
    assembled(entities, relations).unwrap_err().to_string()
}

#[test]
fn an_undeclared_domain_ability_is_refused_for_a_link_or_an_action() {
    let undeclared = |by: &str| Error::Undeclared {
        by: by.into(),
        missing: ShopAbility::Link.ability().to_string(),
        list: "abilities",
    };
    const LINKS: ProgramParts = ProgramParts {
        entities: ENDPOINTS,
        relations: &[Uses::RELATION],
        ..ProgramParts::EMPTY
    };
    let refused = ProgramDecl::assemble("shop.refused", 1, &LINKS).unwrap_err();
    assert_eq!(refused, undeclared("shop.uses"));
    const ACTS: ProgramParts = ProgramParts {
        entities: ENDPOINTS,
        actions: &[ActionDecl::new("shop.link", 1)
            .writes(&[ActionWrite::Row("shop.work_order")])
            .requires(ShopAbility::Link.ability())],
        ..ProgramParts::EMPTY
    };
    let refused = ProgramDecl::assemble("shop.refused", 1, &ACTS).unwrap_err();
    assert_eq!(refused, undeclared("shop.link"));
}

const LINKED: RelationDecl =
    RelationDecl::new("shop.linked", 1, "shop.work_order", "shop.catalog_part")
        .requires_on_target(ShopAbility::Link.ability());

#[test]
fn a_link_by_target_ability_reaching_past_the_link_is_refused() {
    const DETACH: &[RelationDecl] = &[LINKED.laws(&[GraphLaw::OnDelete(DeleteRule::Detach)])];
    const CASCADE: &[RelationDecl] = &[LINKED.laws(&[GraphLaw::OnDelete(DeleteRule::Cascade)])];
    const IDENTIFIED: &[RelationDecl] = &[LINKED.identifiable()];
    const OWNING: &[RelationDecl] = &[LINKED.laws(&[GraphLaw::Owned])];
    const PEERS: RelationDecl =
        RelationDecl::new("shop.peers", 1, "shop.work_order", "shop.work_order")
            .requires_on_target(Ability::Read);
    const SYMMETRIC: &[RelationDecl] = &[PEERS.laws(&[GraphLaw::Symmetric])];
    const DIRECTED: &[RelationDecl] = &[PEERS];
    assert!(assembled(ENDPOINTS, DETACH).is_ok());
    assert!(assembled(ENDPOINTS, DIRECTED).is_ok());
    assert!(refusal(ENDPOINTS, CASCADE).contains("on_delete = cascade"));
    assert!(refusal(ENDPOINTS, IDENTIFIED).contains("identifiable relation"));
    assert!(refusal(ENDPOINTS, OWNING).contains("owning relation"));
    assert!(refusal(ENDPOINTS, SYMMETRIC).contains("symmetric relation"));
}

#[test]
fn a_link_by_target_ability_to_a_co_disclosure_class_is_refused() {
    const CLASSED: &[EntityDecl] = &[WorkOrder::ENTITY, CatalogPart::ENTITY, PartNote::ENTITY];
    const TO_OWNER: &[RelationDecl] = &[LINKED];
    const NOTES: RelationDecl =
        RelationDecl::new("shop.annotates", 1, "shop.work_order", "shop.part_note");
    const TO_CHILD: &[RelationDecl] = &[NOTES.requires_on_target(Ability::Read)];
    for relations in [TO_OWNER, TO_CHILD] {
        let refused = refusal(CLASSED, relations);
        assert!(refused.contains("co-disclosure class"), "{refused}");
    }
    const PLAIN: &[RelationDecl] = &[NOTES];
    assert!(assembled(CLASSED, PLAIN).is_ok());
}
