mod parts;
use parts::{Body, Model};
use worth_query_decl::{worth_part, WorthProducer, WorthEntity};
use worth_query_decl::lowering::{Footprint, RuleDecl, Watch, WorthBoundChangeRule, WorthProducer, WorthRule, WorthEntity};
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
impl ::worth_query_decl::__macro::WorthDeclaration for Budget { type Kind = ::worth_query_decl::lowering::Rule; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>()); }
impl WorthRule for Budget {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Budget>();
}

worth_part! { pub struct Shop; uses: [Model],
    declare: [Budget, Order, Cost],
}

fn register(builder: PartBuilder<'_, Model>) {
    let _ = builder
        .bind_producer::<Cost>(|_, _| Ok(0))
        .bind_footprint(Order::NUMBER, 1, |n| Footprint::Keys(vec![n]))
        .bind_changes::<Budget>(|_| Ok(()));
}

fn main() {}
