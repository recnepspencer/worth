use super::*;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use worth_query_host::{PinnedSnapshot, SnapshotRead, WorkspaceGesture};
use worth_query_open::ProducerStop;

/// How often each shelf's parcel producer ran.
pub(super) type Runs = Arc<Mutex<BTreeMap<EntityId, u64>>>;

pub(super) struct World {
    pub(super) home: Home<Storage>,
    pub(super) s: Session<Storage>,
    pub(super) warehouse: EntityRef<Warehouse>,
    pub(super) shelves: Vec<EntityRef<Shelf>>,
    pub(super) runs: Runs,
}

pub(super) fn text<const N: usize>(value: &str) -> BoundedString<N> {
    BoundedString::new(value).unwrap()
}

/// The entries of `plan` for a shelf that does or does not hold a crate,
/// each a key and where its name comes from.
pub(super) fn entries(plan: &str, crated: bool) -> impl Iterator<Item = (&str, &str)> {
    plan.split_whitespace().filter_map(move |entry| {
        let entry = match (entry.strip_prefix('~'), entry.strip_prefix('^')) {
            (Some(rest), _) => (!crated).then_some(rest)?,
            (_, Some(rest)) => crated.then_some(rest)?,
            (None, None) => entry,
        };
        Some(entry.split_at(entry.find(['=', '<', '!']).unwrap_or(entry.len())))
    })
}

fn split(origin: &str) -> Option<(&str, Side)> {
    let (parent, side) = origin.strip_prefix('<')?.split_once('#')?;
    let index = side.parse().unwrap();
    Some((parent, Side { index }))
}

pub(super) fn stow<W>(
    rows: &mut RowSet<W>,
    shelf: u64,
    plan: &str,
    crated: bool,
) -> Result<u64, ProducerStop>
where
    W: WorthProducer + Emits<Parcel>,
{
    for (key, origin) in entries(plan, crated) {
        let parcel = NewParcel {
            shelf,
            key: text(key),
        };
        let slot = rows.put(PlanKey::word(key), parcel)?;
        let name = if let Some((parent, side)) = split(origin) {
            NamePlan::split::<ParcelNames, _>(PlanKey::word(parent), Role::Side, side)
        } else if let Some(parents) = origin.strip_prefix("<<") {
            let (keeper, absorbed) = parents.split_once('+').unwrap_or((parents, ""));
            let absorbed = absorbed.split('+').filter(|key| !key.is_empty());
            let absorbed: Vec<_> = absorbed.map(PlanKey::word).collect();
            NamePlan::merge_keeping(PlanKey::word(keeper), &absorbed)
        } else if let Some(parents) = origin.strip_prefix('<') {
            let parents: Vec<_> = parents.split('+').map(PlanKey::word).collect();
            NamePlan::merge(&parents)
        } else if let Some(occurrence) = origin.strip_prefix("=$") {
            NamePlan::birth::<SealedNames>(&PlanKey::word(occurrence))
        } else if let Some(occurrence) = origin.strip_prefix('=') {
            NamePlan::birth::<ParcelNames>(&PlanKey::word(occurrence))
        } else if origin == "!" {
            NamePlan::retire()
        } else {
            continue;
        };
        rows.name(slot, name)?;
    }
    Ok(shelf)
}

pub(super) fn open_storage(disk: &RamDisk) -> (Home<Storage>, Runs) {
    let runs = Runs::default();
    let counts = runs.clone();
    let home = worth_query_open::HomeBuilder::<Storage>::new(RamMedia::new(disk), config())
        .bind_recipe::<Locate>(|r, asked| Ok(confined::locate(r, asked)?))
        .bind_row_producer::<Pack>(|r, id, rows| {
            let plan = r.read_field(id, Shelf::CRATES)?;
            for (key, origin) in entries(plan.as_str(), false) {
                let slot = rows.put(PlanKey::word(key), NewCrate { key: text(key) })?;
                rows.link::<Holds>(id.into(), slot.clone().into())?;
                let name = match split(origin) {
                    Some((parent, side)) => {
                        NamePlan::split::<CrateNames, _>(PlanKey::word(parent), Role::Side, side)
                    }
                    None => NamePlan::birth::<CrateNames>(&PlanKey::word(origin)),
                };
                rows.name(slot, name)?;
            }
            Ok(0)
        })
        .bind_row_producer::<Stow>(move |r, id, rows| {
            *counts.lock().unwrap().entry(id.id()).or_default() += 1;
            let crated = r.outgoing::<Holds>(id)?.into_iter().next().is_some();
            let plan = r.read_field(id, Shelf::PARCELS)?;
            Ok(stow(
                rows,
                r.read_field(id, Shelf::NUMBER)?,
                plan.as_str(),
                crated,
            )?)
        })
        .open()
        .unwrap()
        .0;
    (home, runs)
}

/// One warehouse with a numbered shelf for each plan.
pub(super) fn setup(disk: &RamDisk, plans: &[&str]) -> World {
    let (home, runs) = open_storage(disk);
    let who = principal(&home, "keeper", OWNER);
    let s = home.session(who).unwrap();
    let warehouse = warehouse(&s);
    let mut w = World {
        home,
        s,
        warehouse,
        shelves: Vec::new(),
        runs,
    };
    for plan in plans {
        let shelf = w.shelf(warehouse, plan);
        w.shelves.push(shelf);
    }
    w
}

pub(super) fn warehouse<
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, Arrange>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Warehouse>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Shelf>,
>(
    s: &Session<P>,
) -> EntityRef<Warehouse> {
    s.act(Run::fresh(Arrange::one(ArrangeOp::InsertWarehouse {
        revision: 0,
    })))
    .and_then(Acted::executed)
    .unwrap()
    .0
    .warehouses[0]
}

impl World {
    pub(super) fn shelf(&self, warehouse: EntityRef<Warehouse>, plan: &str) -> EntityRef<Shelf> {
        let number = self.shelves.len() as u64;
        self.s
            .act(Run::fresh(Arrange::one(ArrangeOp::InsertShelf {
                warehouse,
                number,
                parcels: text(plan),
                crates: text(""),
            })))
            .and_then(Acted::executed)
            .unwrap()
            .0
            .shelves[0]
    }

    /// Takes down the shelves in `gone` and gives the others their new plans.
    pub(super) fn change(
        &self,
        gone: &[usize],
        plans: &[(usize, &str)],
    ) -> Result<Committed, Error> {
        let mut ops: Vec<_> = plans
            .iter()
            .map(|&(shelf, plan)| ArrangeOp::SetShelfParcels {
                shelf: self.shelves[shelf],
                parcels: text(plan),
            })
            .collect();
        ops.extend(gone.iter().map(|&shelf| ArrangeOp::DeleteShelf {
            shelf: self.shelves[shelf],
        }));
        self.s
            .act(Run::fresh(Arrange {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            }))
            .and_then(Acted::executed)
            .map(|(_, receipt)| receipt)
    }

    /// [`change`](Self::change) as one commit of `gesture`.
    pub(super) fn redraft(
        &self,
        gesture: &WorkspaceGesture<Storage>,
        gone: &[usize],
        plans: &[(usize, &str)],
    ) -> Result<(), Error> {
        let mut ops: Vec<_> = plans
            .iter()
            .map(|&(shelf, plan)| ArrangeOp::SetShelfParcels {
                shelf: self.shelves[shelf],
                parcels: text(plan),
            })
            .collect();
        ops.extend(gone.iter().map(|&shelf| ArrangeOp::DeleteShelf {
            shelf: self.shelves[shelf],
        }));
        gesture
            .act(Run::fresh(Arrange {
                ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
            }))
            .and_then(Acted::executed)
            .map(drop)
    }

    pub(super) fn plan(&self, plans: &[(usize, &str)]) -> Result<Committed, Error> {
        self.change(&[], plans)
    }

    /// Asserts that `plans` is refused for `reason` and lands nothing.
    pub(super) fn refuse(&self, plans: &[(usize, &str)], reason: &str) {
        let before = self.s.pin().unwrap().commit();
        assert_eq!(refusal(self.plan(plans)), reason, "{plans:?}");
        assert_eq!(self.s.pin().unwrap().commit(), before);
    }

    pub(super) fn parcel(&self, shelf: u64, key: &str) -> EntityRef<Parcel> {
        let pin = self.s.pin().unwrap();
        let page = pin.query(Parcels).unwrap();
        let mut ids = page.rows().iter().map(|r| r.id().unwrap());
        ids.find(|&id| {
            let row = pin.row(id).unwrap();
            row.shelf == shelf && row.key.as_str() == key
        })
        .unwrap()
    }

    pub(super) fn name(&self, shelf: u64, key: &str) -> EntityName {
        let id = self.parcel(shelf, key).id();
        self.s.pin().unwrap().name_of(id).unwrap().unwrap()
    }

    pub(super) fn names(&self) -> BTreeMap<String, EntityName> {
        named(&self.s.pin().unwrap())
    }

    pub(super) fn now(&self, name: EntityName) -> Vec<String> {
        resolved(&self.s, name).unwrap()
    }
}

/// Every live parcel as `shelf/key`.
pub(super) fn parcels(s: &Session<Storage>) -> BTreeMap<EntityId, String> {
    let pin = s.pin().unwrap();
    let page = pin.query(Parcels).unwrap();
    let ids = page.rows().iter().map(|r| r.id().unwrap());
    ids.map(|id| {
        let row = pin.row(id).unwrap();
        (id.id(), format!("{}/{}", row.shelf, row.key))
    })
    .collect()
}

/// The name of every live parcel, by `shelf/key`.
pub(super) fn named<
    P: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Query, Parcels>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Parcel>,
>(
    pin: &PinnedSnapshot<P>,
) -> BTreeMap<String, EntityName> {
    let page = pin.query(Parcels).unwrap();
    let ids = page.rows().iter().map(|r| r.id().unwrap());
    ids.map(|id| {
        let row = pin.row(id).unwrap();
        let name = pin.name_of(id.id()).unwrap();
        (format!("{}/{}", row.shelf, row.key), name.unwrap())
    })
    .collect()
}

/// The live parcels `name` leads to, sorted; none once it has retired.
pub(super) fn resolved(s: &Session<Storage>, name: EntityName) -> Result<Vec<String>, Error> {
    let live = parcels(s);
    let selection = NameSelection::AllDescendants;
    let mut found: Vec<_> = match s.pin().unwrap().resolve_name(name, selection)? {
        ResolvedName::Exact(id) => vec![live[&id].clone()],
        ResolvedName::Plural(ids) => ids.iter().map(|id| live[id].clone()).collect(),
        ResolvedName::Retired { .. } => Vec::new(),
        ResolvedName::Ambiguous { candidates } => panic!("{candidates:?}"),
    };
    found.sort();
    Ok(found)
}

pub(super) fn refusal<T: std::fmt::Debug>(result: Result<T, Error>) -> &'static str {
    let error = result.unwrap_err();
    if let worth_query_runtime::ErrorInner::Relational(inner) =
        worth_query_runtime::error_inner(&error)
        && let worth_relational::Error::Naming(reason) = **inner
    {
        return reason;
    }
    panic!("{error:?}")
}
