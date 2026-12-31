use worth_query_decl::{FollowPath};
use worth_query_decl::{WorthEntity};
use worth_query_decl::lowering::{WorthEntity};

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

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "plan.blocked_by", from = Task, to = Task)]
pub struct BlockedBy;

/// The second hop leaves tasks, but the path stands on milestones.
const ASTRAY: FollowPath<Task, Task> =
    FollowPath::targets::<PartOf>().then_targets::<BlockedBy>();

fn main() {}
