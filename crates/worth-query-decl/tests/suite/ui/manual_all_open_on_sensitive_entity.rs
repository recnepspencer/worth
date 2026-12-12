use worth_query_decl::{AllOpen, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "shop.priced")]
pub struct Priced {
    #[worth(sensitive)]
    pub cost: i64,
}

impl AllOpen for Priced {}

fn main() {}
