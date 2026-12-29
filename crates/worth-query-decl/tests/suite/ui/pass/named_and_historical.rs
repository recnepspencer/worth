use worth_query_decl::{
    EntityRef, NameStanding, PersistentNameId, ProgramDecl, ProgramParts, WorthEntity, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "pick.datum")]
pub struct Datum {
    pub state: NameStanding,
    #[worth(named(standing = state))]
    pub target: PersistentNameId,
    #[worth(weak_ref = "the original pick at import")]
    pub original: Option<PersistentNameId>,
}

#[derive(WorthSchema)]
#[worth(entity = "pick.face", disclosed_with = Datum)]
pub struct Face {
    pub datum: EntityRef<Datum>,
}

fn main() {
    let parts = ProgramParts::new().entities(&[Datum::ENTITY, Face::ENTITY]);
    ProgramDecl::assemble("pick", 1, &parts).unwrap();
    let _ = NewDatum {
        target: PersistentNameId::from_bytes([1; 32]),
        original: None,
    }
    .build()
    .unwrap();
}
