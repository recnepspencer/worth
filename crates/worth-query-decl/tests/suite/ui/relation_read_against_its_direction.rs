use worth_query_decl::{ChangedKey, Follow, Scope, ScopeRows, Violation, WorthInvariant, WorthEntity};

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

/// Reads the tasks pointing at a task along `PartOf`, which points at
/// milestones only.
pub struct Upstream;

impl WorthInvariant for Upstream {
    const NAME: &'static str = "plan.upstream";
    type Entity = Task;
    const FOLLOWS: &'static [Follow<Task>] = &[worth_query_decl::FollowPath::targets::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Task>) -> Scope<Task> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Task>, tasks: ScopeRows<'_, Task>) -> Result<(), Violation> {
        for task in tasks.iter() {
            task.reached(worth_query_decl::FollowPath::sources::<PartOf>())?;
        }
        Ok(())
    }
}

fn main() {}
