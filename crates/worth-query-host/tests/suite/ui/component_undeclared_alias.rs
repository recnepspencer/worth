use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthSchema};
use worth_query_host::PinnedSnapshot;

#[derive(WorthSchema)]
#[worth(entity = "fence.part")]
pub struct Part {
    pub number: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "fence.part")]
pub struct Alias {
    pub number: i64,
}

worth_program! {
    pub struct Store;
    name: "fence.store",
    entities: [Part],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn component(pin: &PinnedSnapshot<Store>, part: EntityRef<Part>, alias: EntityRef<Alias>) {
    let _ = pin.component(part, &[], 1, 0);
    let _ = pin.component::<Alias>(alias, &[], 1, 0);
}

fn main() {}
