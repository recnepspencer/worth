use worth_query_decl::facade::application_schema::{fragment::*, ApplicationSchema};
use worth_query_decl::facade::{
    worth_query_conditional_node, WorthQueryEdit, WorthQueryOneOf, WorthQueryRecord,
    WorthQueryScalar, WorthQuerySchema,
};

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "reference.tasks", bindings = NativeScalars, members(Task))]
pub struct Tasks;

#[derive(WorthQuerySchema)]
#[worth_query(entity, aspects(TaskFacts, Exclusive<TaskStatusCases>))]
pub struct Task;

#[derive(WorthQueryRecord)]
#[worth_query(bindings = NativeScalars, aspect = TaskFacts, fragment = Tasks, entity = Task, columns_only)]
pub struct TaskRow {
    pub title: String,
    pub notes: String,
    #[worth_query(optional_record)]
    pub schedule: Option<Schedule>,
}

#[derive(Clone, WorthQueryRecord)]
#[worth_query(bindings = NativeScalars, aspect = ScheduleRecord)]
pub struct Schedule {
    pub day: u64,
    pub hour: Option<u64>,
}

#[derive(WorthQueryEdit)]
#[worth_query(fragment = Tasks, entity = Task, aspect = TaskFacts)]
pub struct ReviseTask {
    #[worth_query(column = TaskRow::COL.title)]
    pub title: FieldEdit<String>,
    #[worth_query(column = TaskRow::COL.notes)]
    pub notes: FieldEdit<String>,
    #[worth_query(optional_record = TaskRow::COL.schedule)]
    pub schedule: FieldEdit<Schedule>,
}

#[derive(WorthQueryOneOf)]
#[worth_query(bindings = NativeScalars)]
pub enum TaskStatus {
    New,
    Ready,
    Blocked,
    Draft,
    Active,
    Paused,
    Reviewed,
    Done,
    Archived,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthQueryScalar)]
#[worth_query(identity = "reference.tasks.priority")]
pub enum Priority {
    Normal = 1,
    Urgent = 4,
}

worth_query_conditional_node!(Reminder in Tasks, Task, TaskFacts => operation "reminder");

fn main() {
    let schema = Tasks::declaration().unwrap();
    let installed = schema
        .member_provenance()
        .fragment_catalog()
        .fragment(Tasks)
        .unwrap();
    let aspect = installed.aspect::<Task, TaskFacts>().unwrap();
    assert_eq!(TaskRow::COL.title.field(), "Title");
    assert_eq!(TaskRow::COL.notes.field(), "Notes");
    assert_eq!(core::mem::size_of_val(&TaskRow::COL.title), 0);
    let edit = ReviseTask {
        title: FieldEdit::Set("Close books".into()),
        notes: FieldEdit::Keep,
        schedule: FieldEdit::Set(Schedule { day: 1, hour: None }),
    };
    let (fields, mut records) = edit.into_edit().unwrap().into_changes();
    let fields: Vec<_> = fields.collect();
    let schedule = records.next().unwrap().resolve(aspect).unwrap();
    assert_eq!(schedule.len(), 3);
    assert_eq!(
        schedule.iter().filter(|(_, value)| value.is_some()).count(),
        2
    );
    let (_, mut records) = ReviseTask {
        title: FieldEdit::Keep,
        notes: FieldEdit::Keep,
        schedule: FieldEdit::Clear,
    }
    .into_edit()
    .unwrap()
    .into_changes();
    assert!(records
        .next()
        .unwrap()
        .resolve(aspect)
        .unwrap()
        .iter()
        .all(|(_, value)| value.is_none()));
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].0.field(), "Title");
    assert_eq!(u64::from(Priority::Urgent), 4);
    assert_eq!(Reminder::reference().location().node_identity(), "reminder");
}
