use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    #[worth(weak_ref = "saved")]
    pub pick: BlobField<PersistentNameId>,
}

fn main() {}
