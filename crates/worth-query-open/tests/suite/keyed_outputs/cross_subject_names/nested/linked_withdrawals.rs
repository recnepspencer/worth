//! The authored link restricts deletion of either endpoint alone. Replacing
//! a case withdraws both endpoints while the new case still needs filling.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.contains", from = Case, to = Parcel)]
pub struct Contains;

#[derive(WorthProducer)]
#[worth(name = "storage.wrap", subject = Warehouse, output = u64, emits(Case), reads(Warehouse::REVISION))]
pub struct Wrap;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.replace_op")]
#[repr(u8)]
pub enum ReplaceOp {
    InsertWarehouse {
        revision: u64,
    } = 1,
    RelateContains {
        case: EntityRef<Case>,
        parcel: EntityRef<Parcel>,
    } = 2,
    SetRevision {
        warehouse: EntityRef<Warehouse>,
        revision: u64,
    } = 3,
}

#[worth_query_host::action(name = "storage.replace", writes(Warehouse, Contains))]
pub fn replace(
    d: &mut worth_query_host::Draft<'_, OwnCases, Replace>,
    op: ReplaceOp,
) -> Result<Option<EntityRef<Warehouse>>, Error> {
    match op {
        ReplaceOp::InsertWarehouse { revision } => Ok(Some(d.insert(Warehouse { revision })?)),
        ReplaceOp::RelateContains { case, parcel } => {
            d.relate::<Contains>(case, parcel)?;
            Ok(None)
        }
        ReplaceOp::SetRevision {
            warehouse,
            revision,
        } => {
            d.set(warehouse, Warehouse::REVISION, revision)?;
            Ok(None)
        }
    }
}

worth_program! {
    pub struct OwnCases;
    name: "storage.own_cases",



    declare: [Warehouse, Case, Parcel, Wrap, Fill, Replace, AllCases, Parcels, Contains],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn linked_withdrawals_release_dependent_writers_with_separate_owners() {
    let home =
        worth_query_open::HomeBuilder::<OwnCases>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<Wrap>(|r, id, rows| {
                let n = r.read_field(id, Warehouse::REVISION)?;
                rows.put(
                    PlanKey::number(n),
                    NewCase {
                        key: text(&n.to_string()),
                    },
                )?;
                Ok(n)
            })
            .bind_row_producer::<Fill>(|r, id, rows| {
                let key = r.read_field(id, Case::KEY)?;
                rows.put(PlanKey::word("inside"), NewParcel { shelf: 0, key })?;
                Ok(1)
            })
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let warehouse = s
        .act(Run::fresh(Replace {
            op: ReplaceOp::InsertWarehouse { revision: 1 },
        }))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .unwrap();
    let pair = |pin: &PinnedSnapshot<OwnCases>| {
        let (cases, parcels) = (pin.query(AllCases).unwrap(), pin.query(Parcels).unwrap());
        let ([case], [parcel]) = (cases.rows(), parcels.rows()) else {
            panic!("one case and one parcel")
        };
        (case.id().unwrap(), parcel.id().unwrap())
    };
    let (case, parcel) = pair(&s.pin().unwrap());
    s.act(Run::fresh(Replace {
        op: ReplaceOp::RelateContains { case, parcel },
    }))
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Contains>(case, parcel).unwrap());
    s.act(Run::fresh(Replace {
        op: ReplaceOp::SetRevision {
            warehouse,
            revision: 2,
        },
    }))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let (new_case, new_parcel) = pair(&pin);
    assert_ne!(case, new_case);
    assert_ne!(parcel, new_parcel);
    assert!(!pin.edge::<Contains>(case, parcel).unwrap());
    assert_eq!(pin.row(new_case).unwrap().key.as_str(), "2");
    assert_eq!(pin.row(new_parcel).unwrap().key.as_str(), "2");
}

#[derive(WorthEntity)]
#[worth(name = "storage.shared_case", disclosed_with = Warehouse, via = warehouse, local_key = PlanKey)]
pub struct SharedCase {
    pub warehouse: EntityRef<Warehouse>,
    pub number: u64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.packed", from = SharedCase, to = Parcel)]
pub struct Packed;

#[derive(WorthQuery)]
#[worth(name = "storage.shared_cases", from = SharedCase, public, order_by(number))]
pub struct SharedCases;

#[derive(WorthProducer)]
#[worth(name = "storage.pack_case", subject = Shelf, output = u64, emits(SharedCase), reads(Shelf::NUMBER))]
pub struct PackCase;

#[derive(WorthProducer)]
#[worth(name = "storage.fill_case", subject = SharedCase, output = u64, emits(Parcel), reads(SharedCase::NUMBER))]
pub struct FillCase;

#[worth_query_host::action(name = "storage.connect", writes(Packed))]
pub fn connect(
    d: &mut worth_query_host::Draft<'_, Shared, Connect>,
    case: EntityRef<SharedCase>,
    parcel: EntityRef<Parcel>,
) -> Result<(), Error> {
    d.relate::<Packed>(case, parcel)
}

worth_program! {
    pub struct Shared;
    name: "storage.shared",




    declare: [Warehouse, Shelf, SharedCase, Parcel, PackCase, FillCase, Arrange, Connect, ParcelNames, SharedCases, Parcels, Packed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn linked_withdrawals_release_dependent_writers_sharing_a_disclosure_owner() {
    let home =
        worth_query_open::HomeBuilder::<Shared>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_row_producer::<PackCase>(|r, id, rows| {
                let number = r.read_field(id, Shelf::NUMBER)?;
                rows.put(PlanKey::number(number), NewSharedCase { number })?;
                Ok(number)
            })
            .bind_row_producer::<FillCase>(|r, id, rows| {
                let shelf = r.read_field(id, SharedCase::NUMBER)?;
                let slot = rows.put(
                    PlanKey::word("inside"),
                    NewParcel {
                        shelf,
                        key: text("inside"),
                    },
                )?;
                rows.name(
                    slot,
                    NamePlan::birth::<ParcelNames>(&PlanKey::number(shelf)),
                )?;
                Ok(shelf)
            })
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "keeper", OWNER)).unwrap();
    let warehouse = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertWarehouse {
            revision: 0,
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .warehouses[0];
    let shelf = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertShelf {
            warehouse,
            number: 1,
            parcels: text(""),
            crates: text(""),
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .shelves[0];
    let pair = |pin: &PinnedSnapshot<Shared>| {
        let (cases, parcels) = (pin.query(SharedCases).unwrap(), pin.query(Parcels).unwrap());
        let ([case], [parcel]) = (cases.rows(), parcels.rows()) else {
            panic!("one case and one parcel")
        };
        (case.id().unwrap(), parcel.id().unwrap())
    };
    let (case, parcel) = pair(&s.pin().unwrap());
    s.act(Run::fresh(Connect { case, parcel }))
        .and_then(Acted::executed)
        .unwrap();
    assert!(s.pin().unwrap().edge::<Packed>(case, parcel).unwrap());
    s.act(Run::fresh(Arrange::one(ArrangeOp::SetShelfNumber {
        shelf,
        number: 2,
    })))
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let (new_case, new_parcel) = pair(&pin);
    assert_ne!(case, new_case);
    assert_ne!(parcel, new_parcel);
    assert!(!pin.edge::<Packed>(case, parcel).unwrap());
    assert_eq!(pin.row(new_case).unwrap().number, 2);
    assert_eq!(pin.row(new_parcel).unwrap().shelf, 2);
}
