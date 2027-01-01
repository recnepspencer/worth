use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthEntity,
};
use worth_query_host::{Draft, Error};

#[derive(WorthEntity)]
#[worth(name = "inst.item")]
pub struct Item {
    pub count: i64,
}

#[worth_query_host::action(name = "inst.edit", writes(Item))]
pub fn edit(d: &mut Draft<'_, App, Edit>) -> Result<i64, Error> {
    let _ = d.insert(Item { count: 1 })?;
    Ok(1)
}



worth_program! {
    pub struct App;
    name: "inst.app",
    declare: [Item, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
