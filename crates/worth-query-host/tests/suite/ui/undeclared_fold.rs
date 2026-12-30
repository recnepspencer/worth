use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, ExactSum, FoldLaw, RebacPolicy, WorthAction,
    WorthFold, WorthProducer, WorthSchema,
};
use worth_query_host::Confined;

#[derive(WorthSchema)]
#[worth(entity = "frame.part")]
pub struct Part {
    pub mass: u64,
}

#[derive(WorthSchema)]
#[worth(relation = "frame.holds", from = Part, to = Part, acyclic)]
pub struct Holds;

#[derive(WorthFold)]
#[worth(fold = "frame.weight", along = Holds, node(Part::MASS), summary = ExactSum<u64>)]
pub struct Weight;
impl FoldLaw for Weight {
    fn node(node: WeightNode) -> ExactSum<u64> {
        ExactSum::of(node.mass)
    }
}

#[derive(WorthProducer)]
#[worth(producer = "frame.loose", evaluation = fresh, question = EntityRef<Part>, output = u64, reads(Part::MASS))]
pub struct Loose;

#[derive(WorthAction)]
#[worth(action = "frame.edit", writes(Part, Holds))]
pub struct Edit {}

worth_program! {
    pub struct Frame;
    name: "frame", entities: [Part], relations: [Holds], folds: [Weight], actions: [Edit], producers: [Loose],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A recipe folds only what its declaration names.
fn folds(c: &Confined<'_, Frame, Loose>, part: EntityRef<Part>) {
    let _ = c.folded::<Weight>(part);
}

fn main() {}
