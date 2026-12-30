use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    #[worth(weak_ref = "saved")]
    pub pick: Option<Payload>,
}
#[derive(WorthBinaryValue)]
#[worth(namespace = "pick.payload")]
pub struct Payload { pub nested: Vec<Option<PersistentNameId>> }

fn main() {}
