//! A case emits the parcel inside it, and shelves authored tags on both. A
//! case that a draft dropped and restored lands with all of them.
use worth_query_ops::OpsReadExt;
mod linked_withdrawals;

use super::handoffs::PinsParcel;
use super::*;
use worth_query_host::{PinnedSnapshot, SnapshotRead};

#[derive(WorthEntity)]
#[worth(name = "storage.case", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Case {
    pub key: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.tags_case", from = Warehouse, to = Case, on_delete = detach)]
pub struct TagsCase;

#[derive(WorthNamingScheme)]
#[worth(name = "storage.cases", entity = Case, role = Role, split(Side = Side))]
pub struct CaseNames;

#[derive(WorthQuery)]
#[worth(name = "storage.all_cases", from = Case, public, order_by(key))]
pub struct AllCases;

#[derive(WorthProducer)]
#[worth(name = "storage.encase", subject = Shelf, output = u64, emits(Case), reads(Shelf::PARCELS))]
pub struct Encase;

#[derive(WorthProducer)]
#[worth(name = "storage.fill", subject = Case, output = u64, emits(Parcel), reads(Case::KEY))]
pub struct Fill;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.tag_op")]
#[repr(u8)]
pub enum TagOp {
    TagBoth {
        warehouse: EntityRef<Warehouse>,
        case: EntityRef<Case>,
        parcel: EntityRef<Parcel>,
    } = 1,
    PinParcel {
        warehouse: EntityRef<Warehouse>,
        parcel: EntityRef<Parcel>,
    } = 2,
}

#[worth_query_host::action(
    name = "storage.tag",
    writes(Warehouse, TagsCase, TagsParcel, PinsParcel)
)]
pub fn tag(d: &mut worth_query_host::Draft<'_, Cases, Tag>, op: TagOp) -> Result<(), Error> {
    match op {
        TagOp::TagBoth {
            warehouse,
            case,
            parcel,
        } => {
            d.relate::<TagsCase>(warehouse, case)?;
            d.relate::<TagsParcel>(warehouse, parcel)
        }
        TagOp::PinParcel { warehouse, parcel } => d.relate::<PinsParcel>(warehouse, parcel),
    }
}

worth_program! {
    pub struct Cases;
    name: "storage.cases",




    declare: [Warehouse, Shelf, Parcel, Case, Encase, Fill, Arrange, Tag, ParcelNames, CaseNames, Parcels, AllCases, TagsCase, TagsParcel, PinsParcel],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open_cases() -> Home<Cases> {
    worth_query_open::HomeBuilder::<Cases>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_row_producer::<Encase>(|r, id, rows| {
            for (key, origin) in entries(r.read_field(id, Shelf::PARCELS)?.as_str(), false) {
                let slot = rows.put(PlanKey::word(key), NewCase { key: text(key) })?;
                rows.name(slot, NamePlan::birth::<CaseNames>(&PlanKey::word(origin)))?;
            }
            Ok(0)
        })
        .bind_row_producer::<Fill>(|r, id, rows| {
            let key = r.read_field(id, Case::KEY)?;
            let slot = rows.put(PlanKey::word("inside"), NewParcel { shelf: 0, key })?;
            rows.name(
                slot,
                NamePlan::birth::<ParcelNames>(&PlanKey::word("inside")),
            )?;
            Ok(0)
        })
        .open()
        .unwrap()
        .0
}

/// The only case and the only parcel.
fn ids(pin: &PinnedSnapshot<Cases>) -> (EntityRef<Case>, EntityRef<Parcel>) {
    let (cases, parcels) = (pin.query(AllCases).unwrap(), pin.query(Parcels).unwrap());
    let ([case], [parcel]) = (cases.rows(), parcels.rows()) else {
        panic!("one case and one parcel");
    };
    (case.id().unwrap(), parcel.id().unwrap())
}

/// Both by identity and key, and whether the warehouse tags each.
fn held(
    pin: &PinnedSnapshot<Cases>,
    warehouse: EntityRef<Warehouse>,
) -> [(EntityId, String, bool); 2] {
    let (case, parcel) = ids(pin);
    let keys = [&pin.row(case).unwrap().key, &pin.row(parcel).unwrap().key];
    let [first, second] = keys.map(|key| key.to_string());
    let tagged = pin.edge::<TagsCase>(warehouse, case).unwrap();
    let inside = pin.edge::<TagsParcel>(warehouse, parcel).unwrap();
    [(case.id(), first, tagged), (parcel.id(), second, inside)]
}

/// Two shelves, of which `full` holds a case.
fn shelves(s: &Session<Cases>, full: usize) -> (EntityRef<Warehouse>, Vec<EntityRef<Shelf>>) {
    let warehouse = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertWarehouse {
            revision: 0,
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .warehouses[0];
    let ops = (0..2)
        .map(|number| {
            let plan = if number == full { "here=thing" } else { "" };
            ArrangeOp::InsertShelf {
                warehouse,
                number: number as u64,
                parcels: text(plan),
                crates: text(""),
            }
        })
        .collect();
    let shelves = s
        .act(Run::fresh(Arrange {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .shelves;
    (warehouse, shelves)
}

#[test]
fn a_restored_case_lands_with_its_parcel_and_the_tags_the_draft_left() {
    check_restored_cases(open_cases);
}

#[test]
fn an_imported_tag_waits_for_its_endpoint_in_a_later_terminal_stage() {
    for renewable in [false, true] {
        check_restored_cases(|| {
            worth_query_open::HomeBuilder::<Cases>::new(RamMedia::new(&RamDisk::new()), config())
                .bind_row_producer::<Encase>(|r, id, rows| {
                    for (key, origin) in entries(r.read_field(id, Shelf::PARCELS)?.as_str(), false)
                    {
                        let slot = rows.put(PlanKey::word(key), NewCase { key: text(key) })?;
                        rows.name(slot, NamePlan::birth::<CaseNames>(&PlanKey::word(origin)))?;
                    }
                    Ok(0)
                })
                .bind_row_producer::<Fill>(move |r, id, rows| {
                    let key = r.read_field(id, Case::KEY)?;
                    let slot = rows.put(PlanKey::word("inside"), NewParcel { shelf: 0, key })?;
                    let plan = if renewable {
                        NamePlan::renewable_birth::<ParcelNames>(&PlanKey::word("inside"))
                    } else {
                        NamePlan::birth::<ParcelNames>(&PlanKey::word("inside"))
                    };
                    rows.name(slot, plan)?;
                    Ok(0)
                })
                .open()
                .unwrap()
                .0
        });
    }
}

fn check_restored_cases(open: impl Fn() -> Home<Cases>) {
    for (from, to, gone) in [
        (0, 1, false),
        (1, 0, false),
        (0, 0, false),
        (0, 1, true),
        (1, 0, true),
    ] {
        for (before, after) in [(true, false), (false, true), (true, true), (false, false)] {
            let home = open();
            let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
            let (warehouse, shelves) = shelves(&s, from);
            let (case, parcel) = ids(&s.pin().unwrap());
            if before {
                s.act(Run::fresh(Tag {
                    op: TagOp::TagBoth {
                        warehouse,
                        case,
                        parcel,
                    },
                }))
                .and_then(Acted::executed)
                .unwrap();
            }
            let gesture = s.begin_gesture().unwrap();
            for (shelf, plan) in [(from, ""), (to, "there=thing")] {
                let op = if gone && shelf == from {
                    ArrangeOp::DeleteShelf {
                        shelf: shelves[shelf],
                    }
                } else {
                    ArrangeOp::SetShelfParcels {
                        shelf: shelves[shelf],
                        parcels: text(plan),
                    }
                };
                gesture
                    .act(Run::fresh(Arrange::one(op)))
                    .and_then(Acted::executed)
                    .unwrap();
            }
            let drafted = gesture.pin().unwrap();
            let (restored, inside) = ids(&drafted);
            assert_eq!((restored, inside), (case, parcel));
            if after {
                gesture
                    .act(Run::fresh(Tag {
                        op: TagOp::TagBoth {
                            warehouse,
                            case,
                            parcel,
                        },
                    }))
                    .and_then(Acted::executed)
                    .unwrap();
            }
            let drafted = held(&gesture.pin().unwrap(), warehouse);
            assert_eq!(drafted.each_ref().map(|(_, _, tag)| *tag), [after; 2]);
            gesture.adopt(None).unwrap();
            assert_eq!(held(&s.pin().unwrap(), warehouse), drafted);
        }
    }
}

/// Main pins the parcel inside a case that the draft drops. The preview
/// shows the refusal that the merge then gives.
#[test]
fn a_preview_shows_the_pin_that_keeps_a_parcel_inside_its_case() {
    for deleted in [false, true] {
        let home = open_cases();
        let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
        let (warehouse, shelves) = shelves(&s, 0);
        let (_, parcel) = ids(&s.pin().unwrap());
        let before = held(&s.pin().unwrap(), warehouse);
        let draft = s.branches().create("draft").unwrap();
        s.branches().switch(draft).unwrap();
        let op = match deleted {
            true => ArrangeOp::DeleteShelf { shelf: shelves[0] },
            false => ArrangeOp::SetShelfParcels {
                shelf: shelves[0],
                parcels: text(""),
            },
        };
        s.act(Run::fresh(Arrange::one(op)))
            .and_then(Acted::executed)
            .unwrap();
        s.branches().switch(MAIN).unwrap();
        s.act(Run::fresh(Tag {
            op: TagOp::PinParcel { warehouse, parcel },
        }))
        .and_then(Acted::executed)
        .unwrap();
        let preview = s
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .unwrap();
        assert!(
            matches!(
                preview.conflicts(),
                [worth_query_host::Conflict::Policy { .. }]
            ),
            "{:?}",
            preview.conflicts()
        );
        let merged = s.branches().merge_branch(draft, None, None);
        let refused = format!("{:?}", merged.map(drop).unwrap_err());
        assert!(refused.contains("BlockedDelete"), "{refused}");
        assert_eq!(held(&s.pin().unwrap(), warehouse), before);
    }
}
