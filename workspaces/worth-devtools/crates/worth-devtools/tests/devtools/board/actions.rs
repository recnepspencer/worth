//! What the owner does to the board: open a task, relabel it, log hours.
use serde::{Deserialize, Serialize};
use worth_query_decl::facade::application_schema::*;
use worth_query_decl::facade::WorthQueryAction;

use super::schema::*;

/// The owner opens `task` in `sprint`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    input = OpenTaskInput, operation = OpenTaskOp, binding = OpenTaskBinding,
    scope = MemberRow::COL.member_id, scope_const = super::access::OWNER,
    delivery = TaskOpened, result = UnitApplicationValueBinding,
    decision = super::handler::OpenDecision, program, principal_only,
    access(
        read_entities: [Sprint];
        read_fields: [SprintRow::COL.sprint_id];
        writes: [TaskRow::COL.task_id, TaskRow::COL.label, TaskRow::COL.hours];
        creates: [Task];
        links: [Plans];
    )
)]
pub struct OpenTask {
    pub sprint: String,
    pub task: String,
    pub label: String,
}

/// The owner relabels `task`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    input = RelabelInput, operation = RelabelOp, binding = RelabelBinding,
    scope = MemberRow::COL.member_id, scope_const = super::access::OWNER,
    delivery = TaskRelabelled, result = UnitApplicationValueBinding,
    decision = super::handler::RelabelDecision, program, principal_only,
    access(
        read_entities: [Task];
        read_fields: [TaskRow::COL.task_id, TaskRow::COL.label];
        writes: [TaskRow::COL.label];
    )
)]
pub struct Relabel {
    pub task: String,
    pub label: String,
}

/// The owner logs `hours` more on `task`.
#[derive(Clone, Debug, Serialize, Deserialize, WorthQueryAction)]
#[worth_query(
    schema = BoardSchema, context = Desk, namespace = BOARD, member,
    input = LogHoursInput, operation = LogHoursOp, binding = LogHoursBinding,
    scope = MemberRow::COL.member_id, scope_const = super::access::OWNER,
    delivery = HoursLogged, result = UnitApplicationValueBinding,
    decision = super::handler::LogHoursDecision, program, principal_only,
    access(
        read_entities: [Task];
        read_fields: [TaskRow::COL.task_id, TaskRow::COL.hours];
        writes: [TaskRow::COL.hours];
    )
)]
pub struct LogHours {
    pub task: String,
    pub hours: i64,
}
