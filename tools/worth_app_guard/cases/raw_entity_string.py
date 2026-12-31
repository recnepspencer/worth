from worth_app_guard.cases import Case

CASES = [
    Case(
        "direct BoundedString field on WorthEntity",
        {
            "src/lib.rs": """
                #[derive(WorthEntity)]
                #[worth(name = "shop.order")]
                pub struct Order {
                    pub supplier: BoundedString<64>,
                }
            """
        },
        errors=1,
    ),
    Case(
        "optional and renamed BoundedString fields on WorthEntity",
        {
            "src/lib.rs": """
                use worth_query_decl::BoundedString as RawStr;
                type Code = RawStr<16>;
                #[derive(WorthEntity)]
                #[worth(name = "shop.item")]
                pub struct Item {
                    pub sku: Option<RawStr<32>>,
                    pub code: Code,
                }
            """
        },
        errors=2,
    ),
    Case(
        "Label, WorthScalar newtype, and SecretField<BoundedString> are allowed",
        {
            "src/lib.rs": """
                #[derive(WorthScalar)]
                #[worth(name = "shop.sku", max = 32, check = valid_sku)]
                pub struct Sku(BoundedString<32>);

                #[derive(WorthEntity)]
                #[worth(name = "shop.order")]
                pub struct Order {
                    pub title: Label<64>,
                    pub sku: Sku,
                    pub secret: Option<SecretField<BoundedString<64>>>,
                }
            """
        },
    ),
    Case(
        "BoundedString on non-entity structs is allowed",
        {
            "src/lib.rs": """
                #[derive(WorthAction)]
                #[worth(name = "shop.open", writes(Order))]
                pub struct OpenOrder {
                    pub raw: BoundedString<32>,
                }

                #[derive(WorthBinaryValue)]
                #[worth(name = "shop.msg")]
                pub struct Msg {
                    pub raw: BoundedString<32>,
                }
            """
        },
    ),
]
