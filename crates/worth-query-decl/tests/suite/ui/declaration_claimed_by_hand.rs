//! A rule left out of a program's list cannot be claimed for it: not by
//! the trait itself, not at another entry's place, not at that of a rule
//! no other crate can name.

use worth_query_decl::{worth_program, BranchAuthorization, __macro::ListedIn, __macro::Place, RebacPolicy, Scope, ScopeRows, Violation, WorthEntity};
use worth_query_decl::lowering::{ChangedKey, Declares, Entity, Rule, WorthInvariant, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "cell.body")]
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
rules!(Claimed Misplaced Unchecked Installed);

mod private {
    use super::*;
    rules!(Concealed);
}

worth_program! {
    pub struct Cells;
    name: "cells",


    
    declare: [Installed, private::Concealed, Body],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Declares<Rule, Claimed> for Cells {}

/// The place of `Installed`.
impl ListedIn<Cells, Rule> for Misplaced {
    type Part = Cells;
    type At = Place<0, 0, 1>;
}

/// The place of `Concealed`.
impl ListedIn<Cells, Rule> for Unchecked {
    type Part = Cells;
    type At = Place<0, 0, 2>;
}

fn proven<P: Declares<Entity, Body> + Declares<Rule, R>, R>() {}

fn main() {
    proven::<Cells, Installed>();
    proven::<Cells, private::Concealed>();
    proven::<Cells, Misplaced>();
    proven::<Cells, Unchecked>();
}
