mod parts;
use parts::{Body, Model};
use worth_query_decl::{
    worth_part, Footprint, RuleDecl, Watch, WorthBoundChangeRule, WorthProducer, WorthRule,
    WorthEntity,
};
use worth_query_open::PartBuilder;

#[derive(WorthProducer)]
#[worth(name = "shop.cost", subject = Body, output = i64)]
pub struct Cost;

#[derive(WorthEntity)]
#[worth(name = "shop.order")]
pub struct Order {
    pub number: u64,
}

pub struct Budget;
impl WorthBoundChangeRule for Budget {
    const NAME: &'static str = "shop.budget";
    const WATCH: &'static [Watch] = &[Watch::rows::<Body>()];
}
impl WorthRule for Budget {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Budget>();
}

worth_part! { pub struct Shop; uses: [Model], entities: [Order], producers: [Cost], rules: [Budget] }

fn register(builder: PartBuilder<'_, Model>) {
    let _ = builder
        .bind_producer::<Cost>(|_, _| Ok(0))
        .bind_footprint(Order::NUMBER, 1, |n| Footprint::Keys(vec![n]))
        .bind_changes::<Budget>(|_| Ok(()));
}

fn main() {}
