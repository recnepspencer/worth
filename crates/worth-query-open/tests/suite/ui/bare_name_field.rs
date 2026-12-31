use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    pub pick: PersistentNameId,
}

fn main() {}
