use worth_query_decl::{EntityRef, EvidenceRef, WorthEntity};
use worth_query_decl::lowering::{AnswerRef, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "shop.item")]
pub struct Item {
    pub cost: u64,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.quote", reads(Item::COST),
        memo(Item::COST), question = EntityRef<Item>, output = u64)]
pub struct Quote;

#[derive(WorthEntity)]
#[worth(name = "shop.price", answers = Quote)]
pub struct Price {
    pub item: EntityRef<Item>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.review")]
pub struct Review {
    pub first: AnswerRef<Price>,
    pub second: Option<AnswerRef<Price>>,
}

fn main() {}
