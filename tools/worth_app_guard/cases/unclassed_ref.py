from worth_app_guard.cases import Case

CASES = [
    Case("an entity reference with no disclosure class", {"src/lib.rs": (
        "#[derive(WorthSchema)]\n#[worth(entity = \"shop.line\")]\n"
        "pub struct PoLine {\n    pub po: EntityRef<PurchaseOrder>,\n    pub qty: i64,\n}\n")}, advisories=1),
    Case("qualified derive, attributed fields and a renamed EntityRef", {"src/lib.rs": (
        "use worth_query_decl::EntityRef as Ref;\n"
        "#[derive(Debug, worth_query_decl::WorthSchema)]\n"
        "pub struct Note {\n    #[worth(sensitive)]\n    pub about: Ref<Order>,\n"
        "    pub by: Option<EntityRef<User>>,\n}\n")}, advisories=2),
    Case("disclosed_with on the struct, independent_disclosure on a field", {"src/lib.rs": (
        "#[worth(disclosed_with = PurchaseOrder, via = po)]\n#[derive(WorthSchema)]\n"
        "pub struct PoLine { pub po: EntityRef<PurchaseOrder> }\n"
        "#[derive(WorthSchema)]\n"
        "pub struct Audit {\n    #[worth(independent_disclosure)]\n    pub subject: EntityRef<User>,\n}\n")}),
    Case("references outside a schema, in comments, and on enums", {"src/lib.rs": (
        "#[derive(Debug)]\npub struct View { pub po: EntityRef<PurchaseOrder> }\n"
        "#[derive(WorthSchema)]\npub struct Plain {\n    // pub po: EntityRef<PurchaseOrder>,\n    pub n: u64,\n}\n"
        "#[derive(WorthSchemaLike)]\npub struct Other { pub po: EntityRef<PurchaseOrder> }\n")}),
]
