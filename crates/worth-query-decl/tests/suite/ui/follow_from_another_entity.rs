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

/// Follows `PartOf` out of milestones, which it never leaves.
pub struct Backwards;

impl WorthInvariant for Backwards {
    const NAME: &'static str = "plan.backwards";
    type Entity = Milestone;
    const FOLLOWS: &'static [Follow<Milestone>] = &[worth_query_decl::FollowPath::targets::<PartOf>().follow()];

    fn prepare_scope(changed: ChangedKey<'_, Milestone>) -> Scope<Milestone> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Milestone>, _: ScopeRows<'_, Milestone>) -> Result<(), Violation> {
        Ok(())
    }
}

fn main() {}
