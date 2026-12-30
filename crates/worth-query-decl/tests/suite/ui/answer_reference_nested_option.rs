#[path = "pass/answer_reference.rs"]
mod shop;
use shop::Price;
use worth_query_decl::{AnswerRef, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "shop.offer")]
pub struct Offer {
    pub quote: Option<Option<AnswerRef<Price>>>,
}

fn main() {}
