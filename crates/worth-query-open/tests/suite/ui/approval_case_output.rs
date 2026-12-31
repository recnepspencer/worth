use worth_query_decl::{worth_program, Ability, BranchAuthorization, QuorumExpr, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{CaseOutput, Confined};
use worth_query_open::HomeBuilder;

#[derive(WorthEntity)]
#[worth(name = "plant.part")]
pub struct Part {
    quantity: u64,
}

#[derive(WorthEntity)]
#[worth(name = "plant.other")]
pub struct Other {
    quantity: u64,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "plant.inspect", reads(Part::QUANTITY), subject = Part, output = Part)]
pub struct Inspect;

const ONE: QuorumExpr = QuorumExpr::AtLeast {
    count: std::num::NonZeroU8::MIN,
    ability: Ability::Approve,
    distinct_from_authors: true,
};

#[derive(WorthAction)]
#[worth(name = "plant.release", subject = part, writes(Part), quorum = ONE, approves = Inspect)]
pub struct Release {
    pub part: worth_query_decl::EntityRef<Part>,
}

worth_program! {
    pub struct Plant;
    name: "plant",

    declare: [Part, Release],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn wrong_output(builder: HomeBuilder<Plant>) {
    let _ = builder.bind_case::<Release>(|reads, _, _| Ok(reads.case(Other { quantity: 1 })));
}

fn unsealed(builder: HomeBuilder<Plant>) {
    let _ = builder.bind_case::<Release>(|_, _, _| Ok(Part { quantity: 1 }));
}

fn escape(reads: &Confined<'_, Plant, Inspect>) -> CaseOutput<'static, Part> {
    reads.case(Part { quantity: 1 })
}

fn main() {}
