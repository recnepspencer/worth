//! A drive program: folders and docs, a doc filed in a folder inheriting
//! the folder's grants, and what its readers produce and query.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, Declares, Entity, EntityRef, NoRefusal,
    RebacPolicy, WorthAction, WorthEntity, WorthQuery, WorthRelation,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Confined, Demanded, Home};
use worth_query_open::HomeBuilder;

use super::{answered, config, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "drive.folder")]
pub struct Folder {
    pub label: BoundedString<16>,
}

#[derive(WorthEntity)]
#[worth(name = "drive.doc")]
pub struct Doc {
    pub size: i64,
}

/// A doc filed in a folder: a grant on the folder covers what it files.
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "drive.filed_in", from = Doc, to = Folder)]
pub struct FiledIn;

/// A doc's size as its reader sees it, or -1 where they see none.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "drive.seen_size", question = EntityRef<Doc>, output = i64, reads(Doc::SIZE))]
pub struct SeenSize;

/// Every doc its reader may see.
#[derive(WorthQuery)]
#[worth(name = "drive.docs", from = Doc, public, order_by(size))]
pub struct Docs;

/// Files and sizes docs.
#[derive(WorthAction)]
#[worth(name = "drive.edit", writes(Folder, Doc, FiledIn))]
pub struct DriveEdit {}

/// The same size, as another recipe passes it on.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "drive.relayed_size", question = EntityRef<Doc>, output = i64, uses(SeenSize))]
pub struct RelayedSize;

worth_program! {
    pub struct Drive;
    name: "drive.core",
    version: 1,
    entities: [Folder, Doc],
    relations: [FiledIn],
    queries: [Docs],
    actions: [DriveEdit],
    recipes: [SeenSize, RelayedSize],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new().inherit_through(FiledIn::RELATION.kind())
    ),
}

/// For any program that has docs.
pub fn seen_size<P: Declares<Entity, Doc>, W>(
    c: &Confined<'_, P, W>,
    doc: &EntityRef<Doc>,
) -> Result<i64, Demanded<NoRefusal>> {
    Ok(c.get_row(*doc)?.map_or(-1, |doc| doc.size))
}

pub fn relay_size(
    c: &Confined<'_, Drive, RelayedSize>,
    doc: &EntityRef<Doc>,
) -> Result<i64, Demanded<NoRefusal>> {
    Ok(answered(c.ask::<SeenSize>(doc)?))
}

/// `builder` with the recipes the drive declares.
pub fn sized(builder: HomeBuilder<Drive>) -> HomeBuilder<Drive> {
    let home = builder.bind_recipe::<SeenSize>(seen_size);
    home.bind_recipe::<RelayedSize>(relay_size)
}

/// A drive on a fresh RAM disk, sizing docs with `size`.
pub fn drive_home(
    size: impl Fn(&Confined<'_, Drive, SeenSize>, &EntityRef<Doc>) -> Result<i64, Demanded<NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> Home<Drive> {
    let home =
        worth_query_open::HomeBuilder::<Drive>::new(RamMedia::new(&RamDisk::new()), config());
    let home = home.bind_recipe::<SeenSize>(size);
    let home = home.bind_recipe::<RelayedSize>(relay_size);
    home.open().expect("the drive opens").0
}
