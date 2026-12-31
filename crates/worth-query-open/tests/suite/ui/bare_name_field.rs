use worth_query_decl::*;

#[derive(WorthEntity)]
#[worth(name = "pick.datum")]
pub struct Datum {
    pub pick: PersistentNameId,
}

fn main() {}
