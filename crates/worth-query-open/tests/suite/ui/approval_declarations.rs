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
#[worth(name = "plant.release", writes(Part), quorum = ONE)]
pub struct NoCase {}

#[derive(WorthAction)]
#[worth(name = "plant.sign", writes(Part), approves = Part)]
pub struct NoQuorum {}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "plant.empty", subject = Part, output = Part)]
pub struct NoReads;

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "plant.unknown", reads(Part::QUANTITY), output = Part)]
pub struct NoSubject;

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "plant.cached", evaluation = history_dependent, reads(Part::QUANTITY), subject = Part, output = Part)]
pub struct Historical;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "plant.total", question = worth_query_decl::EntityRef<Part>, reads(Part::QUANTITY), output = u64)]
pub struct Total;

#[derive(WorthAction)]
#[worth(name = "plant.issue", subject = part, writes(Part), quorum = ONE, approves = Total)]
pub struct NotACase {
    pub part: worth_query_decl::EntityRef<Part>,
}

fn main() {}
