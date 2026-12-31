#[path = "pass/answer_reference.rs"]
mod shop;
use shop::Price;
use worth_query_decl::{AnswerRef, WorthBinaryValue, WorthSchema};

#[derive(WorthBinaryValue)]
#[worth(namespace = "shop.bundle")]
pub struct Bundle {
    pub quote: AnswerRef<Price>,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.package")]
pub struct Package {
    pub bundle: Bundle,
}

fn main() {}
