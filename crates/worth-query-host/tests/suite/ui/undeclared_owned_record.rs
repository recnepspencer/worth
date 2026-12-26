use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, WorthAction, WorthRecord,
    WorthSchema,
};
use worth_query_host::{Draft, Value};

#[derive(WorthSchema)]
#[worth(entity = "fence.parcel")]
pub struct Parcel {
    pub weight: u32,
}

#[derive(WorthRecord)]
#[worth(record = "fence.custody", key(code), access = "owned")]
pub struct Custody {
    pub code: BoundedString<8>,
    pub holder: u64,
}

#[derive(WorthAction)]
#[worth(action = "fence.weigh", writes(Parcel))]
pub struct Weigh {}

worth_program! {
    pub struct Depot;
    name: "fence.depot",
    entities: [Parcel],
    records: [Custody],
    actions: [Weigh],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn peek(draft: &mut Draft<'_, Depot, Weigh>) {
    let _ = draft.record::<Custody>(&[Value::text("a")]);
}

fn main() {}
