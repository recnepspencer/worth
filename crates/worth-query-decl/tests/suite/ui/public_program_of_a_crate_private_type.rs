//! A program lists each type by name, so one other crates can use lists no
//! type less visible than itself.

use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "cell.body")]
pub(crate) struct Body { pub(crate) volume: i64 }

worth_program! {
    pub struct Cells;
    name: "cells",

    
    declare: [Body],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn main() {}
