//! A producer reads names only of the rows its `reads` and `emits`
//! declare, and resolves sides only through a scheme that names such an
//! entity. The crate packer declares no parcels, so it reads none of
//! their names, live or retired, and its caught refusal depends on none of
//! their lineage; no producer may pass another scheme off as one of its own.
use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_query_decl::{lowering::NamingSchemeDecl, lowering::SplitsWith};
use worth_query_host::SnapshotRead;
use worth_query_open::ProducerReads;

/// Claims the crates' target, but the parcels' scheme.
pub struct Forged;

impl WorthNamingScheme for Forged {
    type Target = Crate;
    type Role = Role;
    const SCHEME: NamingSchemeDecl = ParcelNames::SCHEME;
}

impl SplitsWith<Side> for Forged {}

#[derive(Clone, Copy, Debug)]
enum Ask {
    NameOf,
    Resolve,
    Side,
    ForgedSide,
}

/// The read both producers of shelf 0 make of one parcel, and what each
/// answered, by producer.
#[derive(Default)]
struct Probe {
    asked: Mutex<Option<(Ask, EntityId, EntityName)>>,
    answers: Mutex<BTreeMap<&'static str, String>>,
}

#[derive(worth_query_decl::WorthReads)]
#[worth(names(ParcelNames, Forged))]
pub struct NameClaims;

impl Probe {
    fn ask<
        C: worth_query_decl::lowering::ReadsNames<ParcelNames>
            + worth_query_decl::lowering::ReadsNames<Forged>,
    >(
        &self,
        r: &mut ProducerReads<'_, C>,
        by: &'static str,
        shelf: u64,
    ) {
        let Some((ask, id, name)) = *self.asked.lock().unwrap() else {
            return;
        };
        if shelf != 0 {
            return;
        }
        let side = Side { index: 1 };
        let answer = match ask {
            Ask::NameOf => format!("{:?}", r.name_of::<ParcelNames>(id)),
            Ask::Resolve => format!(
                "{:?}",
                r.resolve_name::<ParcelNames>(name, NameSelection::Exact)
            ),
            Ask::Side => format!(
                "{:?}",
                r.resolve_side::<ParcelNames, _>(name, Role::Side, &side)
            ),
            Ask::ForgedSide => {
                format!("{:?}", r.resolve_side::<Forged, _>(name, Role::Side, &side))
            }
        };
        self.answers.lock().unwrap().insert(by, answer);
    }
}

// The reader depends on the final parcel names. A writer cannot read its
// own current population to decide which rows to emit.
#[derive(WorthProducer)]
#[worth(name = "storage.inspector", subject = Shelf, output = u64, reads(Shelf::{NUMBER, PARCELS}, Parcel::SHELF), names(ParcelNames, Forged))]
pub struct Inspector;

worth_program! {
    pub struct Inspected;
    name: "storage.inspected",




    declare: [Warehouse, Shelf, Parcel, Crate, Stow, Pack, Inspector, Arrange, ParcelNames, SealedNames, CrateNames, Parcels, Holds],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(probe: &Arc<Probe>) -> Home<Inspected> {
    let (packer, inspector) = (probe.clone(), probe.clone());
    worth_query_open::HomeBuilder::<Inspected>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_row_producer::<Pack>(move |r, id, rows| {
            let plan = r.read_field(id, Shelf::CRATES)?;
            for (key, origin) in entries(plan.as_str(), false) {
                let slot = rows.put(PlanKey::word(key), NewCrate { key: text(key) })?;
                rows.link::<Holds>(id.into(), slot.clone().into())?;
                rows.name(slot, NamePlan::birth::<CrateNames>(&PlanKey::word(origin)))?;
            }
            let number = r.read_field(id, Shelf::NUMBER)?;
            packer.ask(&mut r.scoped::<ParcelClaims>(), "pack", number);
            Ok(0)
        })
        .bind_row_producer::<Stow>(move |r, id, rows| {
            let plan = r.read_field(id, Shelf::PARCELS)?;
            let number = r.read_field(id, Shelf::NUMBER)?;
            Ok(stow(rows, number, plan.as_str(), false)?)
        })
        .bind_producer::<Inspector>(move |r, id| {
            let number = r.read_field(id, Shelf::NUMBER)?;
            let _ = r.read_field(id, Shelf::PARCELS)?;
            inspector.ask(r, "inspector", number);
            Ok(0)
        })
        .open()
        .unwrap()
        .0
}

#[test]
fn only_a_producer_declaring_parcels_reads_their_names_through_their_own_scheme() {
    let probe = Arc::new(Probe::default());
    let home = open(&probe);
    let who = principal(&home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let warehouse = warehouse(&s);
    let shelf = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertShelf {
            warehouse,
            number: 0,
            parcels: text("p=first"),
            crates: text(""),
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .shelves[0];
    let pin = s.pin().unwrap();
    let parcel = named(&pin)["0/p"];
    let id = pin.resolve_name(parcel, NameSelection::Exact).unwrap();
    let ResolvedName::Exact(id) = id else {
        panic!("{id:?}")
    };
    for (turn, ask) in (0..).zip([Ask::NameOf, Ask::Resolve, Ask::Side, Ask::ForgedSide]) {
        *probe.asked.lock().unwrap() = Some((ask, id, parcel));
        let before = s.pin().unwrap().commit();
        let result = s
            .act(Run::fresh(Arrange::one(ArrangeOp::SetShelfCrates {
                shelf,
                crates: text(&format!("c{turn}=box{turn}")),
            })))
            .and_then(Acted::executed);
        assert!(result.is_err());
        assert_eq!(before, s.pin().unwrap().commit());
        assert!(probe
            .answers
            .lock()
            .unwrap()
            .remove("pack")
            .unwrap()
            .starts_with("Err"));
        let read = s
            .act(Run::fresh(Arrange::one(ArrangeOp::SetShelfParcels {
                shelf,
                parcels: text(&format!("p=first q{turn}")),
            })))
            .and_then(Acted::executed);
        let answer = probe.answers.lock().unwrap().remove("inspector").unwrap();
        // A scheme of the same name is another scheme, though the reader
        // names it too.
        let forged = matches!(ask, Ask::ForgedSide);
        assert_eq!(answer.starts_with("Err"), forged, "{ask:?} {answer}");
        assert_eq!(
            matches!(
                read.as_ref().map_err(worth_query_runtime::error_inner),
                Err(worth_query_runtime::ErrorInner::ProducerDefect {
                    producer,
                    defect: worth_relational::ProducerDefect::Undeclared,
                    ..
                }) if *producer == Inspector::PRODUCER.name()
            ),
            forged,
            "{ask:?} {read:?}"
        );
        assert_eq!(read.is_err(), forged);
    }
}

#[test]
fn a_retired_parcel_name_refuses_the_packer_and_its_lineage_never_wakes_it() {
    let probe = Arc::new(Probe::default());
    let home = open(&probe);
    let who = principal(&home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let warehouse = warehouse(&s);
    let shelf = s
        .act(Run::fresh(Arrange::one(ArrangeOp::InsertShelf {
            warehouse,
            number: 0,
            parcels: text("p=first"),
            crates: text(""),
        })))
        .and_then(Acted::executed)
        .unwrap()
        .0
        .shelves[0];
    let set = |crates: Option<&str>, parcels: &str| {
        let mut ops = Vec::new();
        if let Some(crates) = crates {
            ops.push(ArrangeOp::SetShelfCrates {
                shelf,
                crates: text(crates),
            });
        }
        ops.push(ArrangeOp::SetShelfParcels {
            shelf,
            parcels: text(parcels),
        });
        s.act(Run::fresh(Arrange {
            ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
        }))
        .and_then(Acted::executed)
        .unwrap();
        std::mem::take(&mut *probe.answers.lock().unwrap())
    };
    let pin = s.pin().unwrap();
    let parcel = named(&pin)["0/p"];
    let Ok(ResolvedName::Exact(id)) = pin.resolve_name(parcel, NameSelection::Exact) else {
        panic!("the parcel holds its name")
    };
    set(None, "p!");
    let retired = s.pin().unwrap().resolve_name(parcel, NameSelection::Exact);
    assert!(
        matches!(retired, Ok(ResolvedName::Retired { .. })),
        "{retired:?}"
    );
    *probe.asked.lock().unwrap() = Some((Ask::Resolve, id, parcel));
    let before = s.pin().unwrap().commit();
    let attempt = s
        .act(Run::fresh(Arrange::one(ArrangeOp::SetShelfCrates {
            shelf,
            crates: text("c=box"),
        })))
        .and_then(Acted::executed);
    assert!(attempt.is_err());
    assert_eq!(s.pin().unwrap().commit(), before);
    assert!(probe
        .answers
        .lock()
        .unwrap()
        .remove("pack")
        .unwrap()
        .starts_with("Err"));
    let answers = set(None, "p! q=second");
    assert!(
        answers["inspector"].starts_with("Ok(Retired"),
        "{answers:?}"
    );
    // The name comes back and retires again: its lineage moves, and only
    // the inspector, which declares parcels, is woken by it.
    for (plan, live) in [("p=first q=second", true), ("p! q=second", false)] {
        let answers = set(None, plan);
        assert!(!answers.contains_key("pack"), "{plan}: {answers:?}");
        assert_eq!(
            answers["inspector"].starts_with("Ok(Exact"),
            live,
            "{plan}: {answers:?}"
        );
    }
}
