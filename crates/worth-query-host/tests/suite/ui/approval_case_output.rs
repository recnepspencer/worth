use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, QuorumExpr, RebacPolicy, WorthAction,
    WorthProducer, WorthSchema,
};
use worth_query_host::{CaseOutput, Confined, HomeBuilder};

#[derive(WorthSchema)]
#[worth(entity = "plant.part")]
pub struct Part {
    quantity: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "plant.other")]
pub struct Other {
    quantity: u64,
}

#[derive(WorthProducer)]
#[worth(producer = "plant.inspect", evaluation = fresh, required, reads(Part::QUANTITY), case = Part)]
pub struct Inspect;

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(action = "plant.release", writes(Part), quorum = ONE, approves = Inspect)]
pub struct Release {}

worth_program! {
    pub struct Plant;
    name: "plant", entities: [Part], actions: [Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_output(builder: HomeBuilder<Plant>) {
    let _ = builder.approval_case::<Release>(|reads, _, _| Ok(reads.case(Other { quantity: 1 })));
}

fn unsealed(builder: HomeBuilder<Plant>) {
    let _ = builder.approval_case::<Release>(|_, _, _| Ok(Part { quantity: 1 }));
}

fn escape(reads: &Confined<'_, Plant, Inspect>) -> CaseOutput<'static, Part> {
    reads.case(Part { quantity: 1 })
}

fn main() {}
