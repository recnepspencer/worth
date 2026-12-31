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

/// Reads a milestone a task is part of as if it were a task.
pub struct Mistyped;

impl ::worth_query_decl::__macro::WorthDeclaration for Mistyped { type Kind = ::worth_query_decl::lowering::Rule; type Binding = ::worth_query_decl::__macro::ManualBound; const ENTRY: ::worth_query_decl::__macro::ProgramEntry = ::worth_query_decl::__macro::ProgramEntry::Rule(::worth_query_decl::lowering::RuleDecl::of::<Self>()); }
impl WorthInvariant for Mistyped {
    const NAME: &'static str = "plan.mistyped";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] = &[worth_query_decl::lowering::FollowPath::targets::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            for milestone in task.reached(worth_query_decl::lowering::FollowPath::targets::<PartOf>())?.iter() {
                milestone.get(Task::DONE)?;
            }
        }
        Ok(())
    }
}

fn main() {}
