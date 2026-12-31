use worth_query_decl::lowering::ProgramScope;
use worth_query_decl::lowering::{Declares, Entity};
use worth_query_decl::FormulaField;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthIndex, WorthKey, WorthNameRole, WorthNamingScheme, WorthProducer, WorthReach, WorthReads,
};
pub use worth_query_host::OrderedProbe;
use worth_query_host::{Draft, EntityName, Error, InstalledAction, NameSelection, SnapshotRead};
use worth_query_open::{HomeBuilder, ProducerReads, ProducerStop};

#[derive(WorthEntity)]
#[worth(name = "tasks.board")]
pub struct Board {
    pub version: u64,
}

#[derive(WorthEntity)]
#[worth(name="tasks.task", disclosed_with=Board)]
pub struct Task {
    pub board: EntityRef<Board>,
    pub position: u64,
    #[worth(public_projection)]
    pub cost: i64,
    pub rule: FormulaField<i64>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, WorthKey)]
#[worth(name="tasks.line",version=1,life=owner)]
pub struct Line(pub i64);

#[derive(WorthEntity)]
#[worth(name="tasks.item",disclosed_with=Board,via=board,local_key=Line)]
pub struct Item {
    pub board: EntityRef<Board>,
    pub cost: i64,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="tasks.next",from=Task,to=Task,max_out=1)]
pub struct Next;

#[derive(WorthIndex)]
#[worth(name="tasks.by_cost",on=Task,ordered(cost))]
pub struct ByCost;

#[derive(WorthReach)]
#[worth(name="tasks.chain",over=Task,along(Next),rows=8,edges=8)]
pub struct Chain;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "tasks.role")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}

#[derive(WorthNamingScheme)]
#[worth(name="tasks.names",entity=Task,role=Role)]
pub struct Names;

#[derive(WorthReads)]
#[worth(reads(Task::POSITION))]
pub struct Position;

#[derive(WorthProducer)]
#[worth(name="tasks.cost",subject=Task,output=i64,reads(Task::COST))]
pub struct Cost;

#[derive(WorthProducer)]
#[worth(name="tasks.lines",subject=Task,emits(Item))]
pub struct Lines;

#[derive(WorthProducer)]
#[worth(name="tasks.claims",subject=Task,rank=Task::POSITION,owner=Task::BOARD,
    reads(Task::COST), evaluates(Task::RULE), outgoing(Next), incoming(Next),
    uses(Cost),probes(ByCost),names(Names),linked(Next,Task::COST),
    reads_earlier(Task::COST), uses_earlier(Cost),probes_earlier(ByCost),
    departing(Item::COST),predecessor(Next),disputes(Next),reaches(Chain),includes(Position), output = u64)]
pub struct Claims;

/// What a task costs, asked when it is wanted.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="tasks.price",question=EntityRef<Task>,output=i64,reads(Task::COST))]
pub struct Price;

/// What a board costs, from the prices of its tasks.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="tasks.bill",question=EntityRef<Board>,output=i64,reads(Board::VERSION),uses(Price))]
pub struct Bill;

#[derive(WorthAction)]
#[worth(name = "tasks.edit", writes(Board, Task))]
pub struct Edit {}

impl<P> InstalledAction<P> for Edit
where
    P: ProgramScope + Declares<Entity, Board> + Declares<Entity, Task>,
{
    type Output = EntityRef<Task>;
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, P, Self>,
        _input: Self,
        _resources: &P::Resources,
    ) -> Result<Self::Output, Self::Refusal> {
        let board = d.insert(Board { version: 1 })?;
        d.insert(Task {
            board,
            position: 7,
            cost: 2,
            rule: FormulaField::new("=cost + 1"),
        })
    }
}

worth_program! {
    pub struct Jobs;
    name:"tasks.jobs",

    declare: [Board,Task,Item, Cost, Lines, Edit, Price, Bill],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Every operation `Claims` names. Each refusal fixture makes one of these
/// calls from a set whose declaration omits that single word.
pub fn lawful(
    reads: &mut ProducerReads<'_, Claims>,
    (task, board): (EntityRef<Task>, EntityRef<Board>),
    probe: OrderedProbe<i64>,
    name: EntityName,
) -> Result<(), ProducerStop> {
    reads.exists(task)?;
    reads.read_field(task, Task::COST)?;
    reads.formula_value(task, Task::RULE)?;
    reads.outgoing::<Next>(task)?;
    reads.incoming::<Next>(task)?;
    reads.output::<Cost>(task)?;
    reads.probe::<ByCost>(board, probe.clone())?;
    reads.probe_first::<ByCost>(board, probe.clone())?;
    reads.name_of::<Names>(task.id())?;
    reads.resolve_name::<Names>(name, NameSelection::Exact)?;
    reads.linked_field::<Next, _, _>(task, Task::COST)?;
    reads.rank()?;
    reads.earlier().subjects()?;
    reads.earlier().exists(task)?;
    reads.earlier().read_field(task, Task::COST)?;
    reads.earlier().output::<Cost>(task)?;
    reads.earlier().probe::<ByCost>(board, probe.clone())?;
    for row in reads.departing::<Item>()? {
        row.field(Item::COST)?;
    }
    reads.predecessor::<Next, ByCost>(task, probe)?;
    reads.predecessor_named::<Next, Task>(task, name)?;
    reads.dispute_precedence::<Next>(task, task)?;
    reads.reaches::<Chain>(task, task)?;
    position(&mut reads.scoped(), task)?;
    Ok(())
}

/// A helper states its own set, so it compiles once for every caller.
pub fn position(
    reads: &mut ProducerReads<'_, Position>,
    task: EntityRef<Task>,
) -> Result<u64, ProducerStop> {
    reads.read_field(task, Task::POSITION)
}

pub fn registers(builder: HomeBuilder<Jobs>) -> HomeBuilder<Jobs> {
    builder
        .bind_producer::<Cost>(|reads, task| Ok(reads.read_field(task, Task::COST)?))
        .bind_row_producer::<Lines>(|_, _, _| Ok(()))
        .bind_recipe::<Price>(|c, task| Ok(c.field(*task, Task::COST)?.present().unwrap_or(0)))
        .bind_recipe::<Bill>(|_, _| Ok(0))
}

// The refusal fixtures mean something only while these lawful uses compile.
const _: () = {
    _ = (lawful, position, registers);
};
