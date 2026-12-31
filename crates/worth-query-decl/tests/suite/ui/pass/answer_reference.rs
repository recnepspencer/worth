use worth_query_decl::{AnswerRef, EntityRef, EvidenceRef, WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "shop.item")]
pub struct Item {
    pub cost: u64,
}

#[derive(WorthProducer)]
#[worth(producer = "shop.quote", evaluation = fresh, reads(Item::COST),
        memo(Item::COST), question = EntityRef<Item>, output = u64)]
pub struct Quote;

#[derive(WorthSchema)]
#[worth(entity = "shop.price", answers = Quote)]
pub struct Price {
    pub item: EntityRef<Item>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Quote>,
    #[worth(answer)]
    pub value: Option<u64>,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.review")]
pub struct Review {
    pub first: AnswerRef<Price>,
    pub second: Option<AnswerRef<Price>>,
}

fn main() {}
