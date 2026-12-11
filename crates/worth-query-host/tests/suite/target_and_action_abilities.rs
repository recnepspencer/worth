//! A relation declared `target_ability` links a writer's own row to a row
//! it may only read and link: relating and unrelating need that ability on
//! the target, never write, while the target's fields stay out of the
//! writer's reach, a target it may not read answers exactly as an absent
//! one, and deleting the target detaches sources its deleter may not see.
//! An action declared `requires` runs only for a holder of that ability on
//! its subject: a revoked holder replays no keyed receipt, and a
//! revocation landing mid-attempt refuses the commit with nothing written.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAbilities,
    WorthAction, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, CursorKey, Error, GrantTarget, Home, HomeConfig, RamDisk, RamMedia, Run,
    RunKey, ScopeKey, Session, MAIN,
};

use super::fixture::{clock, grant, text, HOME};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "shop.abilities")]
#[repr(u8)]
pub enum ShopAbility {
    Link = 1,
    ApprovePo = 2,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.work_order")]
pub struct WorkOrder {
    pub title: BoundedString<32>,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.catalog_part")]
pub struct CatalogPart {
    pub name: BoundedString<32>,
    #[worth(sensitive)]
    pub cost: i64,
}

/// A work order uses catalog parts, across partitions: linking one needs
/// `Link` on the part.
#[derive(WorthSchema)]
#[worth(
    relation = "shop.uses",
    from = WorkOrder,
    to = CatalogPart,
    on_delete = detach,
    cross_context,
    target_ability = ShopAbility::Link
)]
pub struct Uses;

#[derive(WorthSchema)]
#[worth(entity = "shop.purchase_order")]
pub struct PurchaseOrder {
    pub approved: bool,
}

#[derive(WorthAction)]
#[worth(action = "shop.plan", writes(WorkOrder, Uses))]
pub struct Plan {}

#[derive(WorthAction)]
#[worth(action = "shop.curate", writes(CatalogPart, PurchaseOrder))]
pub struct Curate {}

#[derive(WorthAction)]
#[worth(action = "shop.approve_po", writes(PurchaseOrder), requires = ShopAbility::ApprovePo)]
pub struct ApprovePo {}

worth_program! {
    pub struct Shop;
    name: "shop.floor",
    entities: [WorkOrder, CatalogPart, PurchaseOrder],
    relations: [Uses],
    actions: [Plan, Curate, ApprovePo],
    abilities: [ShopAbility],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The planners' partition: work orders and purchase orders.
const FLOOR: ScopeKey = ScopeKey::new(0);
/// The curators' partition: the parts catalog.
const CATALOG: ScopeKey = ScopeKey::new(1);
const LINK: Ability = ShopAbility::Link.ability();
const APPROVE_PO: Ability = ShopAbility::ApprovePo.ability();

fn home() -> Home<Shop> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    Home::<Shop>::open(RamMedia::new(&RamDisk::new()), config)
        .expect("the shop home opens")
        .0
}

/// Registers `name` writing on `MAIN` and holding `floor` on the floor
/// partition and `catalog` on the catalog, and opens its session.
fn member(
    home: &Home<Shop>,
    name: &str,
    (floor, catalog): (&[Ability], &[Ability]),
) -> Session<Shop> {
    let who = home
        .governance()
        .register_principal(name.as_bytes())
        .unwrap();
    let main = &[Ability::Read, Ability::Write];
    grant(
        home,
        (&format!("{name}@main"), who),
        main,
        GrantTarget::Branch(MAIN),
    );
    for (scope, held) in [(FLOOR, floor), (CATALOG, catalog)] {
        let label = format!("{name}@{}", scope.get());
        grant(home, (&label, who), held, GrantTarget::Scope(scope));
    }
    home.session(who).unwrap()
}

const WRITE: &[Ability] = &[Ability::Read, Ability::Write];

/// A curator holding the catalog alone, and one part it catalogued.
fn catalogued(home: &Home<Shop>) -> (Session<Shop>, EntityRef<CatalogPart>) {
    let curator = member(home, "curator", (&[], WRITE));
    let part = || CatalogPart {
        name: text("m6 bolt"),
        cost: 12,
    };
    let (part, _) = curator
        .act::<Curate, _>(Run::Fresh, curator.principal(), None, |w| {
            w.in_scope(CATALOG).insert(part())
        })
        .and_then(Acted::executed)
        .unwrap();
    (curator, part)
}

/// A planner holding `catalog` on the catalog, and one work order of its.
fn planning(home: &Home<Shop>, catalog: &[Ability]) -> (Session<Shop>, EntityRef<WorkOrder>) {
    let planner = member(home, "planner", (WRITE, catalog));
    let order = || WorkOrder {
        title: text("rebuild press"),
    };
    let (order, _) = planner
        .act::<Plan, _>(Run::Fresh, planner.principal(), None, |w| w.insert(order()))
        .and_then(Acted::executed)
        .unwrap();
    (planner, order)
}

fn relate(
    planner: &Session<Shop>,
    order: EntityRef<WorkOrder>,
    part: EntityRef<CatalogPart>,
) -> Result<(), Error> {
    planner
        .act::<Plan, _>(Run::Fresh, planner.principal(), None, |w| {
            w.relate::<Uses>(order, part)
        })
        .and_then(Acted::executed)
        .map(drop)
}

#[test]
fn a_link_holder_relates_and_unrelates_a_part_it_may_not_write() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    relate(&planner, order, part).unwrap();
    assert!(planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
    planner
        .act::<Plan, _>(Run::Fresh, planner.principal(), None, |w| {
            w.unrelate::<Uses>(order, part)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(!planner.pin().unwrap().edge::<Uses>(order, part).unwrap());
    let edit = planner
        .act::<Curate, _>(Run::Fresh, planner.principal(), None, |w| {
            w.set(part, CatalogPart::COST, 1)
        })
        .and_then(Acted::executed);
    assert!(matches!(edit, Err(Error::Authz(_))), "{edit:?}");
    assert_eq!(
        planner.pin().unwrap().row(part).unwrap().name,
        text("m6 bolt")
    );
}

#[test]
fn a_reader_without_the_target_ability_may_not_link() {
    let home = home();
    let (_, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read]);
    let head = planner.pin().unwrap().commit();
    let refused = relate(&planner, order, part);
    assert!(matches!(refused, Err(Error::Authz(_))), "{refused:?}");
    assert_eq!(planner.pin().unwrap().commit(), head, "nothing landed");
}

#[test]
fn a_link_without_read_answers_relate_as_for_an_absent_part() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (gone, _) = curator
        .act::<Curate, _>(Run::Fresh, curator.principal(), None, |w| {
            let gone = w.in_scope(CATALOG).insert(CatalogPart {
                name: text("retired"),
                cost: 1,
            })?;
            Ok(gone)
        })
        .and_then(Acted::executed)
        .unwrap();
    curator
        .act::<Curate, _>(Run::Fresh, curator.principal(), None, |w| w.delete(gone))
        .and_then(Acted::executed)
        .unwrap();
    let (planner, order) = planning(&home, &[LINK]);
    let pin = planner.pin().unwrap();
    assert!(matches!(pin.row(part), Err(Error::NotFound(_))));
    assert!(pin.neighbors::<Uses>(order, 8).unwrap().steps().is_empty());
    let head = pin.commit();
    for (target, label) in [(part, "hidden"), (gone, "absent")] {
        let refused = relate(&planner, order, target);
        assert!(
            matches!(refused, Err(Error::NotFound(id)) if id == target.id()),
            "{label}: {refused:?}"
        );
    }
    assert_eq!(planner.pin().unwrap().commit(), head, "nothing landed");
}

#[test]
fn deleting_a_linked_part_detaches_sources_its_deleter_may_not_see() {
    let home = home();
    let (curator, part) = catalogued(&home);
    let (planner, order) = planning(&home, &[Ability::Read, LINK]);
    relate(&planner, order, part).unwrap();
    let pin = curator.pin().unwrap();
    assert!(matches!(pin.row(order), Err(Error::NotFound(_))));
    assert!(pin
        .neighbors_in::<Uses>(part, 8)
        .unwrap()
        .steps()
        .is_empty());
    curator
        .act::<Curate, _>(Run::Fresh, curator.principal(), None, |w| w.delete(part))
        .and_then(Acted::executed)
        .unwrap();
    let after = planner.pin().unwrap();
    assert_eq!(after.row(order).unwrap().title, text("rebuild press"));
    assert!(after
        .neighbors::<Uses>(order, 8)
        .unwrap()
        .steps()
        .is_empty());
}

/// An approver holding `APPROVE_PO` on the floor under its own grant, and
/// one open purchase order.
fn approving(home: &Home<Shop>) -> (Session<Shop>, EntityRef<PurchaseOrder>) {
    let approver = member(home, "approver", (WRITE, &[]));
    let label = ("approver@po", approver.principal());
    grant(home, label, &[APPROVE_PO], GrantTarget::Scope(FLOOR));
    let (po, _) = approver
        .act::<Curate, _>(Run::Fresh, approver.principal(), None, |w| {
            w.insert(PurchaseOrder { approved: false })
        })
        .and_then(Acted::executed)
        .unwrap();
    (approver, po)
}

fn revoke_approval(home: &Home<Shop>) {
    let governance = home.governance();
    let id = governance.grant_id(b"approver@po");
    governance.revoke(GrantTarget::Scope(FLOOR), id).unwrap();
}

#[test]
fn a_revoked_approver_replays_no_keyed_receipt() {
    let home = home();
    let (approver, po) = approving(&home);
    let approve = || {
        let run = Run::Keyed {
            key: RunKey::unbounded([1; 32]),
            request: [2; 32],
        };
        approver.act::<ApprovePo, _>(run, po.id(), None, |w| {
            w.set(po, PurchaseOrder::APPROVED, true)
        })
    };
    assert!(matches!(approve().unwrap(), Acted::Executed(..)));
    assert!(matches!(approve().unwrap(), Acted::Replayed { .. }));
    revoke_approval(&home);
    let replayed = approve();
    assert!(matches!(replayed, Err(Error::Authz(_))), "{replayed:?}");
}

#[test]
fn a_revocation_landing_mid_attempt_refuses_the_approval_with_nothing_written() {
    for run in [
        Run::Fresh,
        Run::Keyed {
            key: RunKey::unbounded([3; 32]),
            request: [4; 32],
        },
    ] {
        let home = home();
        let (approver, po) = approving(&home);
        let mut attempts = 0;
        let refused = approver.act::<ApprovePo, _>(run, po.id(), None, |w| {
            attempts += 1;
            if attempts == 1 {
                revoke_approval(&home);
            }
            w.set(po, PurchaseOrder::APPROVED, true)
        });
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "{run:?}: {refused:?}"
        );
        assert!(
            !approver.pin().unwrap().row(po).unwrap().approved,
            "{run:?}"
        );
        assert_eq!(attempts, 2, "{run:?}: the revocation reran the attempt");
    }
}
