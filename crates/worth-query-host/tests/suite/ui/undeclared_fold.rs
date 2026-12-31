use worth_query_decl::{worth_program, BranchAuthorization, EntityRef, ExactSum, RebacPolicy, WorthAction, WorthFold, WorthEntity};
use worth_query_decl::lowering::{FoldLaw, WorthAction, WorthFold, WorthEntity};
use worth_query_host::Confined;

#[derive(WorthEntity)]
#[worth(name = "frame.part")]
pub struct Part {
    pub mass: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "frame.holds", from = Part, to = Part, acyclic)]
pub struct Holds;

#[derive(WorthFold)]
#[worth(name = "frame.weight", along = Holds, node(Part::MASS), summary = ExactSum<u64>)]
pub struct Weight;
impl FoldLaw for Weight {
    fn node(node: WeightNode) -> ExactSum<u64> {
        ExactSum::of(node.mass)
    }
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "frame.loose", question = EntityRef<Part>, output = u64, reads(Part::MASS))]
pub struct Loose;

#[derive(WorthAction)]
#[worth(name = "frame.edit", writes(Part, Holds))]
pub struct Edit {}

worth_program! {
    pub struct Frame;
    name: "frame",     
    
    declare: [Part, Edit, Weight, Loose, Holds],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A recipe folds only what its declaration names.
fn folds(c: &Confined<'_, Frame, Loose>, part: EntityRef<Part>) {
    let _ = c.fold::<Weight>(part);
}

fn main() {}
