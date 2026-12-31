use super::*;

#[test]
fn assembly_refuses_indexes_on_records_and_dependencies_without_automatic_stages() {
    const BY_RANK: IndexDecl = IndexDecl::new(
        "store.by_rank",
        "store.vault",
        IndexKind::Ordered { fields: &[0] },
    );
    const INDEXED: ProgramParts = ProgramParts::new()
        .records(&[Vault::RECORD])
        .indexes(&[BY_RANK]);
    refused_as(&INDEXED, "store.by_rank", "record");
    const FIRST: ProducerDecl = ProducerDecl::new::<u32>("store.first", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::lowering::Read::Field(Label::NOTE.id())]);
    #[derive(worth_query_decl::WorthProducer)]
    #[worth(name = "store.missing", subject = Label, output = u32, reads(Label::NOTE))]
    struct Missing;
    const LATER: ProducerDecl = ProducerDecl::new::<u32>("store.later", 1)
        .subject::<Label>()
        .reads(&[worth_query_decl::lowering::Read::Uses(
            worth_query_decl::lowering::ProducerRef::of::<Missing>(),
            "store.label",
        )]);
    const STAGES: ProgramParts = ProgramParts::new()
        .entities(&[Label::ENTITY])
        .producers(&[FIRST, LATER]);
    refused_as(&STAGES, "store.later", "settled producer");
}

#[test]
fn a_display_label_cannot_form_part_of_a_record_address() {
    use worth_query_decl::Label;
    #[derive(WorthRecord)]
    #[worth(name = "store.badge", key(rank, title))]
    struct Badge {
        rank: u32,
        title: Label<20>,
    }
    const BADGE: ProgramParts = ProgramParts::new().records(&[Badge::RECORD]);
    refused_as(&BADGE, "store.badge", "display label");
}

#[test]
fn a_hand_built_label_reader_cannot_target_an_emitted_key() {
    use worth_query_decl::lowering::WorthRelation;
    use worth_query_decl::{EntityRef, WorthKey};

    #[derive(WorthEntity)]
    #[worth(name = "store.list")]
    pub struct List {
        pub title: worth_query_decl::Label<32>,
    }
    #[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
    #[worth(name = "store.position", version = 1, life = owner)]
    pub struct Position(u64);
    #[derive(WorthEntity)]
    #[worth(name = "store.line", disclosed_with = List, via = list, emitted_key = Position)]
    pub struct Line {
        pub list: EntityRef<List>,
    }
    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "store.includes", from = List, to = Line)]
    pub struct Includes;

    const WRITE: ProducerDecl = ProducerDecl::new::<u32>("store.write", 1)
        .subject::<List>()
        .emits::<Line>();
    const LINK: ProducerDecl = ProducerDecl::new::<u32>("store.link", 1)
        .subject::<List>()
        .emits::<Includes>()
        .targets(&[Line::ENTITY]);
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[List::ENTITY, Line::ENTITY])
        .relations(&[Includes::RELATION])
        .producers(&[WRITE, LINK]);
    ProgramDecl::assemble("store.program", 1, &PARTS).unwrap();
    const BAD: ProgramParts = PARTS.producers(&[WRITE, LINK.labels(&[List::TITLE.id()])]);
    refused_as(&BAD, "store.link", "a labels reader cannot declare targets");
}

#[test]
fn a_settled_read_of_a_label_must_declare_it_at_assembly() {
    use worth_query_decl::lowering::Read;
    use worth_query_decl::Label;
    #[derive(WorthEntity)]
    #[worth(name = "store.sign")]
    pub struct Sign {
        pub text: Label<16>,
    }
    const READ: ProducerDecl = ProducerDecl::new::<bool>("store.show", 1)
        .subject::<Sign>()
        .reads(&[Read::Field(Sign::TEXT.id())]);
    const PARTS: ProgramParts = ProgramParts::new()
        .entities(&[Sign::ENTITY])
        .producers(&[READ]);
    refused_as(&PARTS, "store.show", "declare labels");
    const VALID: ProgramParts = PARTS.producers(&[READ.labels(&[Sign::TEXT.id()])]);
    ProgramDecl::assemble("store.program", 1, &VALID).unwrap();
}
