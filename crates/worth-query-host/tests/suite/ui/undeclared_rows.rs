use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{Draft, PinnedSnapshot};

#[derive(WorthEntity)]
#[worth(name = "fence.listed")]
pub struct Listed {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.shelf")]
pub struct Shelf {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.bin")]
pub struct Bin {
    pub name: BoundedString<8>,
}

#[derive(WorthEntity)]
#[worth(name = "fence.unlisted")]
pub struct Unlisted {
    pub name: BoundedString<8>,
}

#[derive(WorthAction)]
#[worth(name = "fence.stock", writes(Listed, Shelf, Unlisted))]
pub struct Stock {}

#[derive(WorthAction)]
#[worth(name = "fence.list", writes(Listed, Bin))]
pub struct List {}

worth_program! {
    pub struct Shop;
    name: "fence.shop",

    
    declare: [Listed, Shelf, Bin, Stock, List],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn insert(draft: &mut Draft<'_, Shop, Stock>, row: Unlisted) {
    let _ = draft.insert(row);
}

fn shelve(draft: &mut Draft<'_, Shop, List>, row: Shelf) {
    let _ = draft.insert(row);
}

fn read(snapshot: &PinnedSnapshot<Shop>, id: EntityRef<Unlisted>) {
    let _ = snapshot.row(id);
}

fn main() {}

use worth_query_host::SnapshotRead;
