use worth_query_decl::*;

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    pub pick: PersistentNameId,
}

fn main() {}
