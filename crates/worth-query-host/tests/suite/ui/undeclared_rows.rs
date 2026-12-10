use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy, WorthSchema,
};
use worth_query_host::{ReadAccess, Session, Write};

#[derive(WorthSchema)]
#[worth(entity = "fence.listed")]
pub struct Listed {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.shelf")]
pub struct Shelf {
    pub name: BoundedString<8>,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.unlisted")]
pub struct Unlisted {
    pub name: BoundedString<8>,
}

worth_program! {
    pub struct Shop;
    name: "fence.shop",
    entities: [Listed, Shelf],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn insert(write: &mut Write<'_, Shop>, row: Unlisted) {
    let _ = write.insert(row);
}

fn read(session: &Session<Shop>, id: EntityRef<Unlisted>) {
    let _ = session.read(id);
}

fn main() {}
