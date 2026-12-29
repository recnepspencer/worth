use worth_query_decl::{NameStanding, PersistentNameId, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    pub state: NameStanding,
    #[worth(named(standing = state))]
    pub target: PersistentNameId,
    #[worth(weak_ref = "the original pick at import")]
    pub original: Option<PersistentNameId>,
}

fn main() {
    let _ = NewDatum {
        target: PersistentNameId::from_bytes([1; 32]),
        original: None,
    }.build().unwrap();
}
