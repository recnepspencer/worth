//! Calling `Session::act` with a closure or with an action lacking
//! `InstalledAction<P>` fails to compile.

use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity,
};
use worth_query_host::{Draft, Error, Run, Session};

#[derive(WorthEntity)]
#[worth(name = "inst.item")]
pub struct Item {
    pub count: i64,
}

#[worth_query_host::action(name = "inst.edit", writes(Item))]
pub fn edit(d: &mut Draft<'_, App, Edit>) -> Result<(), Error> {
    let _ = d.insert(Item { count: 1 })?;
    Ok(())
}

#[derive(WorthAction)]
#[worth(name = "inst.uninstalled", writes(Item))]
pub struct Uninstalled {}

worth_program! {
    pub struct App;
    name: "inst.app",
    declare: [Item, Edit, Uninstalled],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn rejected(session: &Session<App>) {
    let _ = session.act(Run::fresh(Edit {}), |_d, _| Ok(()));
    let _ = session.act(Run::fresh(Uninstalled {}));
}

fn main() {}
