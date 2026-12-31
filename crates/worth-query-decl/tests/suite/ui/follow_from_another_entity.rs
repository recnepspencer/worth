use worth_query_decl::{Scope, ScopeRows, Violation, WorthEntity};
use worth_query_decl::lowering::{ChangedKey, Follow, WorthInvariant, WorthEntity};

#[derive(WorthEntity)]
#[worth(name = "plan.task")]
pub struct Task {
    pub done: bool,
}

#[derive(WorthEntity)]
#[worth(name = "plan.milestone")]
pub struct Milestone {
    pub reached: bool,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.part_of", from = Task, to = Milestone)]
pub struct PartOf;

/// Follows `PartOf` out of milestones, which it never leaves.
pub struct Backwards;

impl ::worth_query_decl::__macro::WorthDeclaration for Backwards { type Kind = ::worth_query_decl::lowering::Rule; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>()); }
impl WorthInvariant for Backwards {
    const NAME: &'static str = "plan.backwards";
    type Entity = Milestone;
    const FOLLOWS: &'static [Follow<Milestone>] = &[worth_query_decl::lowering::FollowPath::targets::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Milestone>) -> Scope<Milestone> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Milestone>, _: ScopeRows<'_, Milestone>) -> Result<(), Violation> {
        Ok(())
    }
}

fn main() {}
