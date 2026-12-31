from worth_app_guard.cases import Case

CASES = [
    Case("a relation payload also classifies its references", {"src/lib.rs": (
        "#[derive(WorthRelation)] struct Link { author: EntityRef<User> }")}, advisories=1),
    Case("answer subject and part owner alone inherit disclosure", {"src/lib.rs": (
        "#[derive(WorthEntity)] #[worth(answers = Cost)] struct Answer { subject: EntityRef<Line>,"
        "#[worth(answer = job)] value: Option<EntityRef<Other>> }"
        "#[derive(WorthEntity)] #[worth(part_of = model::Answer)] struct Part { "
        "other: EntityRef<User>, answer: EntityRef<model::Answer> }")}, advisories=2),
    Case("an entity reference with no disclosure class", {"src/lib.rs": (
        "#[derive(WorthEntity)]\n#[worth(name = \"shop.line\")]\n"
        "pub struct PoLine {\n    pub po: EntityRef<PurchaseOrder>,\n    pub qty: i64,\n}\n")}, advisories=1),
    Case("qualified derive, attributed fields and a renamed EntityRef", {"src/lib.rs": (
        "use worth_query_decl::EntityRef as Ref;\n"
        "#[derive(Debug, worth_query_decl::WorthEntity)]\n"
        "pub struct Note {\n    #[worth(sensitive)]\n    pub about: Ref<Order>,\n"
        "    pub by: Option<EntityRef<User>>,\n}\n")}, advisories=2),
    Case("only the via field is backed by the class", {"src/lib.rs": (
        "#[worth(disclosed_with = PurchaseOrder, via = po)]\n#[derive(WorthEntity)]\n"
        "pub struct PoLine { pub po: EntityRef<PurchaseOrder> }\n"
        "#[derive(WorthEntity)]\n#[worth(name = \"shop.audit\", disclosed_with = User, via = subject)]\n"
        "pub struct Audit {\n    pub subject: EntityRef<User>,\n    pub order: EntityRef<Order>,\n}\n")}, advisories=1),
    Case("inferred owner, explicit link and historical pointer", {"src/lib.rs": (
        '#[derive(WorthEntity)] #[worth(disclosed_with = Desk)] struct Ticket {'
        'desk: EntityRef<Desk>, #[worth(link = FiledBy)] by: EntityRef<User>,'
        '#[worth(weak_ref = "former clerk")] prior: Option<EntityRef<User>> }')}),
    Case("references outside a schema, in comments, and on enums", {"src/lib.rs": (
        "#[derive(Debug)]\npub struct View { pub po: EntityRef<PurchaseOrder> }\n"
        "#[derive(WorthEntity)]\npub struct Plain {\n    // pub po: EntityRef<PurchaseOrder>,\n    pub n: u64,\n}\n"
        "#[derive(WorthEntityLike)]\npub struct Other { pub po: EntityRef<PurchaseOrder> }\n")}),
    Case("answer subject and packed owner are managed", {"src/lib.rs": (
        '#[derive(WorthEntity)] #[worth(name="a.run", answers = Price)] struct Run {'
        '#[worth(evidence)] asked: EvidenceRef<Price>, subject: EntityRef<Order>,'
        '#[worth(answer = job)] result: Option<u64> }'
        '#[derive(WorthEntity)] #[worth(name="a.part", part_of = jobs::Run, key(k))]'
        'struct Part { k: u64, run: worth_query_decl::EntityRef<jobs::Run> }')}),
    Case("other fields on managed rows still need a posture", {"src/lib.rs": (
        '#[derive(WorthEntity)] #[worth(name="a.run", answers = Price)] struct Run {'
        'subject: EntityRef<Order>, #[worth(answer)] result: Option<EntityRef<User>>,'
        '#[worth(evidence)] asked: EvidenceRef<Price>, extra: EntityRef<Other> }'
        '#[derive(WorthEntity)] #[worth(name="a.part", part_of = Run, key(k))]'
        'struct Part { owner: EntityRef<Run>, other: EntityRef<User>, prior: Option<EntityRef<Run>> }'
    )}, advisories=4),
]
