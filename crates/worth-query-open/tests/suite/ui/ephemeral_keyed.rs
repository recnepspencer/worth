use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthEntity,
};
use worth_query_host::{Draft, Error};

#[derive(WorthEntity)]
#[worth(name = "inst.item")]
pub struct Item {
    pub count: i64,
}

#[worth_query_host::action(ephemeral, name = "inst.edit", writes(Item))]
pub fn edit(d: &mut Draft<'_, App, Edit>) -> Result<(), Error> {
    let _ = d.insert(Item { count: 1 })?;
    Ok(())
}



worth_program! {
    pub struct App;
    name: "inst.app",
    declare: [Item, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn keyed(session:&worth_query_host::Session<App>) {
    let _ = session.act_keyed(worth_query_host::IdempotencyKey::unbounded([0;32]), Edit {});
}
fn main() {}
