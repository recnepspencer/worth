#[path = "pass/answer_reference.rs"]
mod shop;
use shop::Price;
use worth_query_decl::{WorthBinaryValue, WorthEntity};
use worth_query_decl::lowering::{AnswerRef, WorthEntity};

#[derive(WorthBinaryValue)]
#[worth(name = "shop.bundle")]
pub struct Bundle {
    pub quote: AnswerRef<Price>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.package")]
pub struct Package {
    pub bundle: Bundle,
}

fn main() {}
