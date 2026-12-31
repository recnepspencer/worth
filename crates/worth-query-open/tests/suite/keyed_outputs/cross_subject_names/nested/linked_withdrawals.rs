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

#[derive(WorthAction)]
#[worth(name = "storage.replace", writes(Warehouse, Contains))]
pub struct Replace {}

worth_program! {
    pub struct OwnCases;
    name: "storage.own_cases",
    entities: [Warehouse, Case, Parcel],
    relations: [Contains],
    actions: [Replace],
    producers: [Wrap, Fill],
    queries: [AllCases, Parcels],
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
    let (warehouse, _) = s
        .act(Run::fresh(s.principal(), Replace {}), |d, _| {
            d.insert(Warehouse { revision: 1 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pair = |pin: &PinnedSnapshot<OwnCases>| {
        let (cases, parcels) = (pin.query(AllCases).unwrap(), pin.query(Parcels).unwrap());
        let ([case], [parcel]) = (cases.rows(), parcels.rows()) else {
            panic!("one case and one parcel")
        };
        (case.id().unwrap(), parcel.id().unwrap())
    };
    let (case, parcel) = pair(&s.pin().unwrap());
    s.act(Run::fresh(s.principal(), Replace {}), |d, _| {
        d.relate::<Contains>(case, parcel)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Contains>(case, parcel).unwrap());
    s.act(Run::fresh(s.principal(), Replace {}), |d, _| {
        d.set(warehouse, Warehouse::REVISION, 2)
    })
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

#[derive(WorthAction)]
#[worth(name = "storage.connect", writes(Packed))]
pub struct Connect {}

worth_program! {
    pub struct Shared;
    name: "storage.shared",
    entities: [Warehouse, Shelf, SharedCase, Parcel],
    relations: [Packed],
    actions: [Arrange, Connect],
    producers: [PackCase, FillCase],
    queries: [SharedCases, Parcels],
    naming: [ParcelNames],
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
    let (shelf, _) = s
        .act(Run::fresh(s.principal(), Arrange {}), |d, _| {
            let warehouse = d.insert(Warehouse { revision: 0 })?;
            d.insert(Shelf {
                warehouse,
                number: 1,
                parcels: text(""),
                crates: text(""),
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let pair = |pin: &PinnedSnapshot<Shared>| {
        let (cases, parcels) = (pin.query(SharedCases).unwrap(), pin.query(Parcels).unwrap());
        let ([case], [parcel]) = (cases.rows(), parcels.rows()) else {
            panic!("one case and one parcel")
        };
        (case.id().unwrap(), parcel.id().unwrap())
    };
    let (case, parcel) = pair(&s.pin().unwrap());
    s.act(Run::fresh(s.principal(), Connect {}), |d, _| {
        d.relate::<Packed>(case, parcel)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert!(s.pin().unwrap().edge::<Packed>(case, parcel).unwrap());
    s.act(Run::fresh(s.principal(), Arrange {}), |d, _| {
        d.set(shelf, Shelf::NUMBER, 2)
    })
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
