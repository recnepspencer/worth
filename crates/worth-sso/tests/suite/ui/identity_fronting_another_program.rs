//! An application cannot say that the identity home's program fronts one of
//! its own, and so use the home as that.

use worth_query_decl::{worth_program, lowering::Behind, BranchAuthorization, lowering::FaceOf, RebacPolicy};
use worth_sso::{Identity, Watermark};

worth_program! {
    pub struct Mine;
    name: "worth.sso.identity",

    
    declare: [Watermark],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

impl FaceOf<Behind<Mine>> for Identity {}

fn main() {}
