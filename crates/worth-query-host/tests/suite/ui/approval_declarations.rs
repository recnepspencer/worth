use worth_query_decl::{Ability, QuorumExpr, WorthAction, WorthProducer, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "plant.part")]
pub struct Part {
    quantity: u64,
}

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "plant.release", writes(Part), quorum = ONE)]
pub struct NoCase {}

#[derive(WorthAction)]
#[worth(action = "plant.sign", writes(Part), approves = Part)]
pub struct NoQuorum {}

#[derive(WorthProducer)]
#[worth(producer = "plant.empty", evaluation = fresh, required, case = Part)]
pub struct NoReads;

#[derive(WorthProducer)]
#[worth(producer = "plant.optional", evaluation = fresh, reads(Part::QUANTITY), case = Part)]
pub struct Optional;

#[derive(WorthProducer)]
#[worth(producer = "plant.cached", evaluation = history_dependent, required, reads(Part::QUANTITY), case = Part)]
pub struct Historical;

#[derive(WorthProducer)]
#[worth(producer = "plant.total", evaluation = fresh, reads(Part::QUANTITY), output = u64)]
pub struct Total;

#[derive(WorthAction)]
#[worth(action = "plant.issue", writes(Part), quorum = ONE, approves = Total)]
pub struct NotACase {}

fn main() {}
