#[path = "pass/answer_reference.rs"]
mod shop;
use shop::Price;
use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{AnswerRef, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "shop.offer")]
pub struct Offer {
    pub quote: Option<Option<AnswerRef<Price>>>,
}

fn main() {}
