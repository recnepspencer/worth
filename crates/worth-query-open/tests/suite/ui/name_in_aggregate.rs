use worth_query_decl::*;
use worth_query_decl::lowering::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    #[worth(weak_ref = "saved")]
    pub pick: Option<Payload>,
}
#[derive(WorthBinaryValue)]
#[worth(name = "pick.payload")]
pub struct Payload { pub nested: Vec<Option<PersistentNameId>> }

fn main() {}
