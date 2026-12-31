use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthRecord};
use worth_query_decl::lowering::{WorthAction, WorthRecord};
use worth_query_host::Draft;

#[derive(WorthRecord)]
#[worth(name = "fence.ceremony", key(challenge), expiring, ttl_secs = 300)]
pub struct Ceremony {
    pub challenge: BoundedString<32>,
    pub kind: u8,
}

#[derive(WorthAction)]
#[worth(name = "fence.begin", writes(Ceremony))]
pub struct Begin {}

worth_program! {
    pub struct Auth;
    name: "fence.auth",


    
    declare: [Begin, Ceremony],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn begin(draft: &mut Draft<'_, Auth, Begin>, ceremony: Ceremony) {
    let _ = draft.put_record(ceremony);
}

fn main() {}
