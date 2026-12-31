use worth_query_decl::{ChangedKey, Follow, Scope, ScopeRows, Violation, WorthInvariant, WorthSchema};

#[derive(WorthSchema)]
#[worth(entity = "plan.task")]
pub struct Task {
    pub done: bool,
}

#[derive(WorthSchema)]
#[worth(entity = "plan.milestone")]
pub struct Milestone {
    pub reached: bool,
}

#[derive(WorthSchema)]
#[worth(relation = "plan.part_of", from = Task, to = Milestone)]
pub struct PartOf;

/// Reads a milestone a task is part of as if it were a task.
pub struct Mistyped;

impl WorthInvariant for Mistyped {
    const NAME: &'static str = "plan.mistyped";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] = &[worth_query_decl::FollowPath::targets::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            for milestone in task.reached(worth_query_decl::FollowPath::targets::<PartOf>())?.iter() {
                milestone.get(Task::DONE)?;
            }
        }
        Ok(())
    }
}

fn main() {}
