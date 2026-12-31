use super::*;

#[test]
fn entity_schemes_admit_typed_splits_only_on_branch_entities() {
    let plain = NamingSchemeDecl::new::<Role>("store.names", 1, "store.label");
    let naming: &'static [NamingSchemeDecl] = Box::leak(Box::new([plain]));
    let parts = ProgramParts {
        entities: &[Label::ENTITY],
        naming,
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("store.program", 1, &parts).expect("a plain entity scheme lowers");
    const SPLIT: &[SplitRule] = &[SplitRule::new(
        1,
        TypeFingerprint::__derived_new("store.ordinal", 1),
    )];
    let naming = Box::leak(Box::new([plain.splits(SPLIT)]));
    ProgramDecl::assemble("store.program", 1, &ProgramParts { naming, ..parts })
        .expect("one declared role admits multiple values");
    const HOME: &[NamingSchemeDecl] =
        &[NamingSchemeDecl::new::<Role>("store.names", 1, "store.yard").splits(SPLIT)];
    let home = ProgramParts {
        entities: &[Yard::ENTITY],
        naming: HOME,
        ..ProgramParts::EMPTY
    };
    refused_as(&home, "store.names", "branch entity");
}

#[test]
fn assembly_refuses_indexes_on_records_and_dependencies_without_automatic_stages() {
    const BY_RANK: IndexDecl = IndexDecl::new(
        "store.by_rank",
        "store.vault",
        IndexKind::Ordered { fields: &[0] },
    );
    const INDEXED: ProgramParts = ProgramParts {
        records: &[Vault::RECORD],
        indexes: &[BY_RANK],
        ..ProgramParts::EMPTY
    };
    refused_as(&INDEXED, "store.by_rank", "record");
    const FIRST: ProducerDecl = ProducerDecl::new::<u32>("store.first", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::Read::Field(Label::NOTE.id())]);
    #[derive(worth_query_decl::WorthProducer)]
    #[worth(producer = "store.missing", subject = Label, output = u32, reads(Label::NOTE))]
    struct Missing;
    const LATER: ProducerDecl = ProducerDecl::new::<u32>("store.later", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::Read::Uses(
            worth_query_decl::ProducerRef::of::<Missing>(),
            "store.label",
        )]);
    const STAGES: ProgramParts = ProgramParts {
        entities: &[Label::ENTITY],
        producers: &[FIRST, LATER],
        ..ProgramParts::EMPTY
    };
    refused_as(&STAGES, "store.later", "settled producer");
}

#[test]
fn a_display_label_cannot_form_part_of_a_record_address() {
    use worth_query_decl::Label;
    #[derive(WorthRecord)]
    #[worth(record = "store.badge", key(rank, title))]
    struct Badge {
        rank: u32,
        title: Label<20>,
    }
    const BADGE: ProgramParts = ProgramParts {
        records: &[Badge::RECORD],
        ..ProgramParts::EMPTY
    };
    refused_as(&BADGE, "store.badge", "display label");
}

#[test]
fn a_hand_built_label_reader_cannot_target_an_emitted_key() {
    use worth_query_decl::{EntityRef, WorthKey, WorthRelation};

    #[derive(WorthSchema)]
    #[worth(entity = "store.list")]
    pub struct List {
        pub title: worth_query_decl::Label<32>,
    }
    #[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
    #[worth(key = "store.position", version = 1, life = owner)]
    pub struct Position(u64);
    #[derive(WorthSchema)]
    #[worth(entity = "store.line", disclosed_with = List, via = list, emitted_key = Position)]
    pub struct Line {
        pub list: EntityRef<List>,
    }
    #[derive(WorthSchema)]
    #[worth(relation = "store.includes", from = List, to = Line)]
    pub struct Includes;

    const WRITE: ProducerDecl = ProducerDecl::new::<u32>("store.write", 1)
        .subject::<List>()
        .emits::<Line>();
    const LINK: ProducerDecl = ProducerDecl::new::<u32>("store.link", 1)
        .subject::<List>()
        .emits::<Includes>()
        .targets(&[Line::ENTITY]);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[List::ENTITY, Line::ENTITY],
        relations: &[Includes::RELATION],
        producers: &[WRITE, LINK],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble("store.program", 1, &PARTS).unwrap();
    const BAD: ProgramParts = ProgramParts {
        producers: &[WRITE, LINK.labels(&[List::TITLE.id()])],
        ..PARTS
    };
    refused_as(&BAD, "store.link", "a labels reader cannot declare targets");
}

#[test]
fn a_settled_read_of_a_label_must_declare_it_at_assembly() {
    use worth_query_decl::{Label, Read};
    #[derive(WorthSchema)]
    #[worth(entity = "store.sign")]
    pub struct Sign {
        pub text: Label<16>,
    }
    const READ: ProducerDecl = ProducerDecl::new::<bool>("store.show", 1)
        .subject::<Sign>()
        .reads(&[Read::Field(Sign::TEXT.id())]);
    const PARTS: ProgramParts = ProgramParts {
        entities: &[Sign::ENTITY],
        producers: &[READ],
        ..ProgramParts::EMPTY
    };
    refused_as(&PARTS, "store.show", "declare labels");
    const VALID: ProgramParts = ProgramParts {
        producers: &[READ.labels(&[Sign::TEXT.id()])],
        ..PARTS
    };
    ProgramDecl::assemble("store.program", 1, &VALID).unwrap();
}
