use worth_query_decl::{worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthRecord, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthRecord, WorthEntity, Value};
use worth_query_host::Draft;

#[derive(WorthEntity)]
#[worth(name = "fence.parcel")]
pub struct Parcel {
    pub weight: u32,
}

#[derive(WorthRecord)]
#[worth(name = "fence.custody", key(code), access = "owned")]
pub struct Custody {
    pub code: BoundedString<8>,
    pub holder: u64,
}

#[derive(WorthAction)]
#[worth(name = "fence.weigh", writes(Parcel))]
pub struct Weigh {}

worth_program! {
    pub struct Depot;
    name: "fence.depot",


    
    declare: [Parcel, Weigh, Custody],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn peek(draft: &mut Draft<'_, Depot, Weigh>) {
    let _ = draft.record::<Custody>(&BoundedString::new("a").unwrap());
}

fn main() {}
