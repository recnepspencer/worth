use part_model::Model;
use worth_query_decl::{worth_part};
use worth_query_decl::lowering::{Contains};

worth_part! { pub struct Empty; }

impl Contains<Model> for Empty {}

fn main() {}
