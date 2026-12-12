use worth_http::{ActionCodec, Error, QueryCodec};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthQuery, WorthSchema,
};

#[derive(WorthSchema)]
#[worth(entity = "mount.item")]
pub struct Item {
    pub count: i64,
}

#[derive(WorthQuery)]
#[worth(query="mount.stock",from=Item,public,order_by(count),select(count),limit=5)]
pub struct Stock;

#[derive(WorthAction)]
#[worth(action = "mount.order", writes(Item))]
pub struct Order {}

worth_program! {
    pub struct Store;
    name: "store", entities: [Item], actions: [Order], queries: [Stock],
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
    type Input = ();
    type Output = ();
}

#[derive(WorthQuery)]
#[worth(query="mount.audit",from=Item,public,order_by(count),select(count),limit=5)]
pub struct Audit;

pub struct OtherCodec;
impl QueryCodec<Audit> for OtherCodec {
    fn decode(_: &serde_json::Value) -> Result<Audit, Error> {
        Ok(Audit)
    }
}
