#[path = "pass/answer_reference.rs"]
mod shop;
use shop::Price;
use worth_query_decl::{AnswerRef, BoundedVec, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "shop.batch")]
pub struct Batch {
    pub quotes: BoundedVec<AnswerRef<Price>, 4>,
    pub pair: [AnswerRef<Price>; 2],
}

fn main() {}
