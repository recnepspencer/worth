use worth_query_decl::{lowering::AllOpen, WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "shop.priced")]
pub struct Priced {
    #[worth(sensitive)]
    pub cost: i64,
}

impl AllOpen for Priced {}

fn main() {}
