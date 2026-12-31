use worth_query_decl::WorthEntity;

#[derive(WorthEntity)]
#[worth(name = "freeze.item", frozen_when(STATE = u32::MAX))]
pub struct Item {
    pub state: u32,
}

fn main() {}
