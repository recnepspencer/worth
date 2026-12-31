use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity, EdgeDirection};
use worth_query_host::{Error, PinnedSnapshot, SnapshotRead, Walk};
use worth_query_ops::{OpsReadExt, WalkLimit};

#[derive(WorthEntity)]
#[worth(name = "fence.part")]
pub struct Part {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.bin")]
pub struct Bin {
    pub name: BoundedString<8>,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fence.attached", from = Part, to = Part)]
pub struct Attached;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "fence.stored_in", from = Part, to = Bin)]
pub struct StoredIn;

#[derive(WorthAction)]
#[worth(name = "fence.edit", writes(Part, Bin, Attached, StoredIn))]
pub struct Edit {}

worth_program! {
    pub struct Store;
    name: "fence.store",



    declare: [Part, Bin, Edit, Attached, StoredIn],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// The lawful twin: each read typed by the relation's own endpoints.
fn lawful(
    pin: &PinnedSnapshot<Store>,
    (part, bin): (EntityRef<Part>, EntityRef<Bin>),
) -> Result<(Walk<Bin>, Walk<Part>, bool, Walk<Part>), Error> {
    Ok((
        pin.neighbors::<StoredIn>(part, 8)?,
        pin.neighbors_in::<StoredIn>(bin, 8)?,
        pin.edge::<StoredIn>(part, bin)?,
        pin.walk::<Attached>(part, EdgeDirection::Out, WalkLimit::UNBOUNDED)?,
    ))
}

/// A bin is not a relation's source, a part not its target.
fn swapped_ends(pin: &PinnedSnapshot<Store>, (part, bin): (EntityRef<Part>, EntityRef<Bin>)) {
    let _ = pin.neighbors::<StoredIn>(bin, 8);
    let _ = pin.edge::<StoredIn>(bin, part);
}

/// The neighbours of a part over `StoredIn` are bins, never parts.
fn wrong_row_type(pin: &PinnedSnapshot<Store>, part: EntityRef<Part>) {
    let _: Result<Walk<Part>, Error> = pin.neighbors::<StoredIn>(part, 8);
}

/// A walk goes many edges deep, so only a relation from a row type to
/// itself walks.
fn walk_across_types(pin: &PinnedSnapshot<Store>, part: EntityRef<Part>) {
    let _ = pin.walk::<StoredIn>(part, EdgeDirection::Out, WalkLimit::UNBOUNDED);
}

fn main() {}

#[derive(worth_query_decl::WorthProjection)]
#[worth(of = Bin)]
struct BinName {
    name: BoundedString<8>,
}

#[derive(worth_query_decl::WorthProjection)]
#[worth(of = Part)]
struct PartName {
    name: BoundedString<8>,
}

fn lawful_batch(pin: &PinnedSnapshot<Store>, part: EntityRef<Part>) -> Result<(), Error> {
    let bins = pin.neighbors_many::<StoredIn, BinName>(&[part], 8)?;
    pin.project_many::<BinName>(bins.unique_targets())?;
    pin.neighbors_in_many::<StoredIn, PartName>(bins.unique_targets(), 8)?;
    Ok(())
}

fn wrong_batch(pin: &PinnedSnapshot<Store>, part: EntityRef<Part>, bin: EntityRef<Bin>) {
    let _ = pin.project_many::<BinName>(&[part]);
    let _ = pin.neighbors_many::<StoredIn, PartName>(&[part], 8);
    let _ = pin.neighbors_many::<StoredIn, BinName>(&[bin], 8);
}

use worth_query_host::SnapshotRead;
