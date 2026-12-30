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
use world::*;
use worth_id::EntityId;
use worth_query_decl::{
    BoundedString, Emits, WorthNameDiscriminator, WorthNameRole, WorthNamingScheme,
};
use worth_query_host::{EntityName, NamePlan, NameSelection, ResolvedName, RowSet};

#[derive(WorthSchema)]
#[worth(entity = "storage.warehouse")]
pub struct Warehouse {
    pub revision: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "storage.shelf", disclosed_with = Warehouse)]
pub struct Shelf {
    pub warehouse: EntityRef<Warehouse>,
    pub number: u64,
    pub parcels: BoundedString<2048>,
    pub crates: BoundedString<64>,
}

#[derive(WorthSchema)]
#[worth(entity = "storage.parcel", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Parcel {
    #[worth(public_projection)]
    pub shelf: u64,
    pub key: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(WorthSchema)]
#[worth(entity = "storage.crate", disclosed_with=Warehouse, via=warehouse, local_key=PlanKey)]
pub struct Crate {
    pub key: BoundedString<16>,

    pub warehouse: worth_query_decl::EntityRef<Warehouse>,
}

#[derive(WorthSchema)]
#[worth(relation = "storage.holds", from = Shelf, to = Crate)]
pub struct Holds;

/// An authored link to an emitted row. It stays for as long as the row does.
#[derive(WorthSchema)]
#[worth(relation = "storage.tags_parcel", from = Warehouse, to = Parcel, on_delete = detach)]
pub struct TagsParcel;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(namespace = "storage.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, WorthNameDiscriminator)]
#[worth(namespace = "storage.side", role = Role)]
pub struct Side {
    index: u64,
}

#[derive(WorthNamingScheme)]
#[worth(scheme = "storage.parcels", entity = Parcel, role = Role, split(Side = Side))]
pub struct ParcelNames;

/// A second scheme for parcels, whose names never join the others.
#[derive(WorthNamingScheme)]
#[worth(scheme = "storage.sealed_parcels", entity = Parcel, role = Role, split(Side = Side))]
pub struct SealedNames;

#[derive(WorthNamingScheme)]
#[worth(scheme = "storage.crates", entity = Crate, role = Role, split(Side = Side))]
pub struct CrateNames;

#[derive(WorthQuery)]
#[worth(query = "storage.all_parcels", from = Parcel, public, order_by(shelf))]
pub struct Parcels;

#[derive(WorthProducer)]
#[worth(producer = "storage.stow", subject = Shelf, output = u64, emits(Parcel), reads(Shelf::{NUMBER, PARCELS}, Crate::KEY), outgoing(Holds))]
pub struct Stow;

type ParcelClaims = crate::suite::Unlisted<undeclared::NameClaims>;
#[derive(WorthProducer)]
#[worth(includes(ParcelClaims), producer = "storage.pack", subject = Shelf, output = u64, emits(Crate, Holds), reads(Shelf::{CRATES, NUMBER}))]
pub struct Pack;

#[derive(WorthAction)]
#[worth(action = "storage.arrange", writes(Warehouse, Shelf))]
pub struct Arrange {}

#[derive(WorthProducer)]
#[worth(producer = "storage.locate", evaluation = fresh, output = u64, reads(Parcel::SHELF))]
pub struct Locate;

worth_program! {
    pub struct Storage;
    name: "storage.core",
    entities: [Warehouse, Shelf, Parcel, Crate],
    relations: [Holds],
    actions: [Arrange],
    producers: [Stow, Pack, Locate],
    queries: [Parcels],
    naming: [ParcelNames, SealedNames, CrateNames],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}
