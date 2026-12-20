use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthSchema};
use worth_query_host::{Draft, Error, ExecutionBudget, HomeConfig, Session};

#[derive(WorthSchema)]
#[worth(entity = "escape.row")]
pub struct Row {
    pub rank: i64,
}

#[derive(WorthAction)]
#[worth(action = "escape.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "escape.records",
    entities: [Row],
    actions: [Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// An action's work is platform-owned and unbounded: neither its budget nor
// the door that reads one may reach a caller, who would pass it on as both
// the operator ceiling and a job's budget.
pub fn escape(
    draft: &mut Draft<'_, Records, Change>,
    config: HomeConfig,
    session: &Session<Records>,
) -> Result<(), Error> {
    let mut escaped = None;
    draft.edit_ordered(
        &[()],
        |view, _| Ok::<ExecutionBudget, Error>(view.work().budget()),
        |_, budget| {
            escaped = Some(budget);
            Ok(())
        },
    )?;
    let mut door = None;
    draft.edit_ordered(
        &[()],
        |view, _| Ok::<ExecutionBudget, Error>(worth_query_host::budget_of(view.work())),
        |_, budget| {
            door = Some(budget);
            Ok(())
        },
    )?;
    if let Some(unbounded) = escaped.or(door) {
        let _config = config.max_job_budget(unbounded);
        let _job = session.compute_job("unbounded", unbounded)?;
    }
    Ok(())
}

fn main() {}
