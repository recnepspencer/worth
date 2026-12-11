use worth_query_decl::{FollowPath, WorthSchema};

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

#[derive(WorthSchema)]
#[worth(relation = "plan.blocked_by", from = Task, to = Task)]
pub struct BlockedBy;

/// The second hop leaves tasks, but the path stands on milestones.
const ASTRAY: FollowPath<Task, Task> =
    FollowPath::targets::<PartOf>().then_targets::<BlockedBy>();

fn main() {}
