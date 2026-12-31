use worth_http::{ActionCodec, Error, QueryCodec};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity, WorthQuery,
};

#[derive(WorthEntity)]
#[worth(name = "mount.item")]
pub struct Item {
    pub count: i64,
    pub file: Option<worth_query_decl::BlobField<i64>>,
    pub token: Option<worth_query_decl::SecretField<i64>>,
}

#[derive(WorthQuery)]
#[worth(name="mount.stock",from=Item,public,order_by(count),select(count),limit=5)]
pub struct Stock;

#[derive(WorthAction)]
#[worth(name = "mount.order", writes(Item))]
pub struct Order {}

#[derive(WorthAction)]
#[worth(name = "mount.named_order", writes(Item))]
pub struct NamedOrder {
    pub count: i64,
}

worth_program! {
    pub struct Store;
    name: "store", entities: [Item], actions: [Order, NamedOrder], queries: [Stock],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}
worth_program! {
    pub struct Foreign;
    name: "foreign", entities: [Item], actions: [], queries: [],
    authorization: BranchAuthorization::all_from(RebacPolicy::new())
}

pub struct Json;
impl QueryCodec<Stock> for Json {
    fn decode(_: &serde_json::Value) -> Result<Stock, Error> {
        Ok(Stock)
    }
}
impl ActionCodec<Order> for Json {
    type Output = ();
}

#[derive(WorthQuery)]
#[worth(name="mount.audit",from=Item,public,order_by(count),select(count),limit=5)]
pub struct Audit;

pub struct OtherCodec;
impl QueryCodec<Audit> for OtherCodec {
    fn decode(_: &serde_json::Value) -> Result<Audit, Error> {
        Ok(Audit)
    }
}
