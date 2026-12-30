use worth_query_decl::WorthSchema;

#[derive(WorthSchema)]
#[worth(entity = "freeze.item", frozen_when(STATE = u32::MAX))]
pub struct Item {
    pub state: u32,
}

fn main() {}
