//! Shelves keep parcels. Each shelf's plan is its whole set, so a parcel can
//! leave one shelf while its successors land on others in the same commit.
//!
//! A plan lists `key`, `key=birth`, `key<parent#side`, `key<left+right` (a
//! new name), `key<<keeper+absorbed` (the keeper's name) and `key!` (retire).
//! A birth `key=$birth` has a scheme of its own. `~` and `^` keep an entry to
//! the shelf without or with a crate, which another producer emits a wave
//! earlier.
mod absorptions;
mod anchors;
mod branches;
mod cascades;
mod confined;
mod differential;
mod drafts;
mod handoffs;
mod landings;
mod lineage;
mod nested;
mod placements;
mod quint_traces;
mod ranked;
mod rebirth;
mod refusals;
mod stored;
mod undeclared;
mod waves;
mod world;

use super::super::fixture::{OWNER, VIEWER};
use super::*;
use crate::suite::fixture::PlanKey;
use confined::Locate;
use world::*;
use worth_id::EntityId;
use worth_query_decl::lowering::WorthNamingScheme;
use worth_query_decl::{
    advanced_naming::WorthNameDiscriminator, advanced_naming::WorthNameRole,
    advanced_naming::WorthNamingScheme, lowering::Emits, BoundedString,
};
use worth_query_host::{EntityName, NameSelection, ResolvedName};
use worth_query_open::{advanced_naming::NamePlan, RowSet};

#[derive(WorthEntity)]
#[worth(name = "storage.warehouse")]
pub struct Warehouse {
    pub revision: u64,
}

#[derive(WorthEntity)]
#[worth(name = "storage.shelf", disclosed_with = Warehouse)]
pub struct Shelf {
    pub warehouse: EntityRef<Warehouse>,
    pub number: u64,
    pub parcels: BoundedString<2048>,
    pub crates: BoundedString<64>,
}

#[derive(WorthEntity)]
#[worth(name = "storage.parcel", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Parcel {
    #[worth(public_projection)]
    pub shelf: u64,
    pub key: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(WorthEntity)]
#[worth(name = "storage.crate", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Crate {
    pub key: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.holds", from = Shelf, to = Crate)]
pub struct Holds;

/// An authored link to an emitted row. It stays for as long as the row does.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "storage.tags_parcel", from = Warehouse, to = Parcel, on_delete = detach)]
pub struct TagsParcel;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "storage.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(name = "storage.side", role = Role)]
pub struct Side {
    index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(name = "storage.parcels", entity = Parcel, role = Role, split(Side = Side))]
pub struct ParcelNames;

/// A second scheme for parcels, whose names never join the others.
#[derive(WorthNamingScheme)]
#[worth(name = "storage.sealed_parcels", entity = Parcel, role = Role)]
pub struct SealedNames;

#[derive(WorthNamingScheme)]
#[worth(name = "storage.crates", entity = Crate, role = Role, split(Side = Side))]
pub struct CrateNames;

#[worth_query_decl::listing(name = "storage.all_parcels", from = Parcel, public, order_by(shelf))]
pub struct Parcels;

#[derive(WorthProducer)]
#[worth(name = "storage.stow", subject = Shelf, output = u64, emits(Parcel), reads(Shelf::{NUMBER, PARCELS}, Crate::KEY), outgoing(Holds))]
pub struct Stow;

type ParcelClaims = crate::suite::Unlisted<undeclared::NameClaims>;
#[derive(WorthProducer)]
#[worth(includes(ParcelClaims), name = "storage.pack", subject = Shelf, output = u64, emits(Crate, Holds), reads(Shelf::{CRATES, NUMBER}))]
pub struct Pack;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "storage.arrange_op")]
#[repr(u8)]
pub enum ArrangeOp {
    InsertWarehouse {
        revision: u64,
    } = 1,
    InsertShelf {
        warehouse: EntityRef<Warehouse>,
        number: u64,
        parcels: BoundedString<2048>,
        crates: BoundedString<64>,
    } = 2,
    SetWarehouseRevision {
        warehouse: EntityRef<Warehouse>,
        revision: u64,
    } = 3,
    MoveWarehouseScope {
        warehouse: EntityRef<Warehouse>,
        scope: u64,
    } = 4,
    SetShelfParcels {
        shelf: EntityRef<Shelf>,
        parcels: BoundedString<2048>,
    } = 5,
    SetShelfCrates {
        shelf: EntityRef<Shelf>,
        crates: BoundedString<64>,
    } = 6,
    SetShelfNumber {
        shelf: EntityRef<Shelf>,
        number: u64,
    } = 7,
    DeleteShelf {
        shelf: EntityRef<Shelf>,
    } = 8,
    DeleteWarehouse {
        warehouse: EntityRef<Warehouse>,
    } = 9,
    AbortWithNotFound {
        id: EntityId,
    } = 10,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.arrange_out",version=1,life=owner)]
pub struct ArrangeOut {
    pub warehouses: worth_query_decl::BoundedVec<EntityRef<Warehouse>, 4096>,
    pub shelves: worth_query_decl::BoundedVec<EntityRef<Shelf>, 4096>,
}

#[derive(worth_query_decl::WorthAction)]
#[worth(name = "storage.arrange", writes(Warehouse, Shelf))]
pub struct Arrange {
    pub ops: worth_query_decl::BoundedVec<ArrangeOp, 4096>,
}

impl Arrange {
    pub fn one(op: ArrangeOp) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(vec![op]).unwrap(),
        }
    }
}

impl<P> worth_query_host::InstalledAction<P> for Arrange
where
    P: worth_query_decl::lowering::ProgramScope
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Warehouse>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Entity, Shelf>
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, Arrange>,
{
    type Made = ArrangeOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, P, Self>,
        input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = ArrangeOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                ArrangeOp::InsertWarehouse { revision } => {
                    out.warehouses.try_push(d.insert(Warehouse { revision })?)?;
                }
                ArrangeOp::InsertShelf {
                    warehouse,
                    number,
                    parcels,
                    crates,
                } => {
                    out.shelves.try_push(d.insert(Shelf {
                        warehouse,
                        number,
                        parcels,
                        crates,
                    })?)?;
                }
                ArrangeOp::SetWarehouseRevision {
                    warehouse,
                    revision,
                } => d.set(warehouse, Warehouse::REVISION, revision)?,
                ArrangeOp::MoveWarehouseScope { warehouse, scope } => d.move_scope(
                    warehouse,
                    worth_query_decl::ScopeKey::__from_raw_storage(scope),
                )?,
                ArrangeOp::SetShelfParcels { shelf, parcels } => {
                    d.set(shelf, Shelf::PARCELS, parcels)?
                }
                ArrangeOp::SetShelfCrates { shelf, crates } => {
                    d.set(shelf, Shelf::CRATES, crates)?
                }
                ArrangeOp::SetShelfNumber { shelf, number } => {
                    d.set(shelf, Shelf::NUMBER, number)?
                }
                ArrangeOp::DeleteShelf { shelf } => d.delete(shelf)?,
                ArrangeOp::DeleteWarehouse { warehouse } => d.delete(warehouse)?,
                ArrangeOp::AbortWithNotFound { id } => {
                    return Err(worth_query_host::Error::not_found_entity(id));
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Storage;
    name: "storage.core",





    declare: [Warehouse, Shelf, Parcel, Crate, Stow, Pack, Arrange, ParcelNames, SealedNames, CrateNames, Parcels, Locate, Holds],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
