//! A rule left out of a program's list cannot be claimed for it: not by
//! the trait itself, not at another entry's place, not as an unnamed entry.

use worth_query_decl::{
    worth_program, BranchAuthorization, ChangedKey, Declares, Entity, Listed, Place, RebacPolicy,
    Rule, Scope, ScopeRows, Unnamed, Violation, WorthInvariant, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "cell.body")]
pub struct Body { pub volume: i64 }

macro_rules! rules {
    ($($rule:ident)*) => {$(
        pub struct $rule;
        impl WorthInvariant for $rule {
            const NAME: &'static str = "cell.closed";
            type Entity = Body;
            fn prepare_scope(_: ChangedKey<'_, Body>) -> Scope<Body> { Scope::table() }
            fn check(_: &Scope<Body>, _: ScopeRows<'_, Body>) -> Result<(), Violation> { Ok(()) }
        }
    )*};
}
rules!(Claimed Misplaced Hidden Installed);

worth_program! {
    pub struct Cells;
    name: "cells",
    entities: [Body],
    rules: [Installed],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Declares<Rule, Claimed> for Cells {}

/// The place of `Installed`.
impl Listed<Rule, Misplaced> for Cells {
    type At = Place<0, 0, 1>;
    type Named = Misplaced;
}

impl Listed<Rule, Hidden> for Cells {
    type At = Place<0, 0, 1>;
    type Named = Unnamed;
}

fn proven<P: Declares<Entity, Body> + Declares<Rule, R>, R>() {}

fn main() {
    proven::<Cells, Installed>();
    proven::<Cells, Misplaced>();
    proven::<Cells, Hidden>();
}
