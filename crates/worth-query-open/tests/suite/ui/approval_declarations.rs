use worth_query_decl::{Ability, QuorumExpr, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "plant.part")]
pub struct Part {
    quantity: u64,
}

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(name = "plant.release", writes(Part), quorum(ONE))]
pub struct NoReview {}

#[derive(WorthAction)]
#[worth(name = "plant.sign", writes(Part), quorum(ONE,reviewing=inspect))]
pub struct NoSubject {}

fn main() {}
