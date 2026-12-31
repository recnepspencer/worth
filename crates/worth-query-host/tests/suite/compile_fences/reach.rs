use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, TopologicalRank, WorthProducer,
    WorthReach, WorthRelation, WorthSchema,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Error, PinnedSnapshot};
#[derive(WorthSchema)]
#[worth(entity = "pick.order")]
pub struct Order {
    pub code: u64,
}
#[derive(WorthSchema)]
#[worth(entity="pick.task", disclosed_with=Order)]
pub struct Task {
    pub order: EntityRef<Order>,
    pub rank: u64,
}
#[derive(WorthSchema)]
#[worth(relation="pick.member",from=Task,to=Order)]
pub struct Member;
#[derive(WorthSchema)]
#[worth(relation="pick.before",from=Task,to=Task)]
pub struct Before;
#[derive(WorthProducer)]
#[worth(producer="pick.slot", subject = Task, output=u64, rank=Task::RANK, owner=Task::ORDER, footprint=global("ordered plan"))]
pub struct Slot;
#[derive(WorthReach)]
#[worth(reach="pick.path", over=Task, along(Before), rows=4, edges=6)]
pub struct Path;
#[derive(WorthReach)]
#[worth(reach="pick.other", over=Task, along(Before), rows=4, edges=6)]
pub struct Other;
worth_program! {
    pub struct Picks;
    name:"pick.world", entities:[Task,Order], relations:[Member,Before],producers:[Slot],
    topological_ranks:[TopologicalRank::new(Task::RANK,&Member::RELATION,&[Before::RELATION])],
    reaches:[Path], authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
pub fn lawful(
    p: &PinnedSnapshot<Picks>,
    a: EntityRef<Task>,
    b: EntityRef<Task>,
) -> Result<bool, Error> {
    p.reaches::<Path>(a, b)
}
