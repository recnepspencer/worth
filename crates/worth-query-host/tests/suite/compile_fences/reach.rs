use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
    WorthReach,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Error, PinnedSnapshot};
#[derive(WorthEntity)]
#[worth(name = "pick.order")]
pub struct Order {
    pub code: u64,
}
#[derive(WorthEntity)]
#[worth(name="pick.task", disclosed_with=Order)]
pub struct Task {
    pub order: EntityRef<Order>,
    #[worth(rank(group = Member, along(Before)))]
    pub rank: u64,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="pick.member",from=Task,to=Order)]
pub struct Member;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="pick.before",from=Task,to=Task)]
pub struct Before;
#[derive(WorthProducer)]
#[worth(name="pick.slot", subject = Task, output=u64, rank=Task::RANK, owner=Task::ORDER, footprint=global("ordered plan"))]
pub struct Slot;
#[derive(WorthReach)]
#[worth(name="pick.path", over=Task, along(Before), rows=4, edges=6)]
pub struct Path;
#[derive(WorthReach)]
#[worth(name="pick.other", over=Task, along(Before), rows=4, edges=6)]
pub struct Other;
worth_program! {
    pub struct Picks;
    name:"pick.world",
    declare: [Path, Task,Order, Slot, Member,Before],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
pub fn lawful(
    p: &PinnedSnapshot<Picks>,
    a: EntityRef<Task>,
    b: EntityRef<Task>,
) -> Result<bool, Error> {
    p.reaches::<Path>(a, b)
}
