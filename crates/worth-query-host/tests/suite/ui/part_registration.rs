mod parts;
use parts::{Body, Model};
use worth_query_decl::{
    worth_part, Footprint, RuleDecl, Watch, WorthBoundChangeRule, WorthProducer, WorthRule,
    WorthSchema,
};
use worth_query_host::PartBuilder;

#[derive(WorthProducer)]
#[worth(producer = "shop.cost", evaluation = fresh, output = i64, reads(Body), required)]
pub struct Cost;

#[derive(WorthSchema)]
#[worth(entity = "shop.order")]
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
        .produce::<Cost, Body>(|_, _| Ok(0))
        .footprint(Order::NUMBER, |n| Footprint::Keys(vec![n]))
        .bind_changes::<Budget>(|_| Ok(()));
}

fn main() {}
