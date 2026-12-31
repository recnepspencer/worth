use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthEntity};
use worth_query_host::{Draft, Error, ExecutionBudget, PinnedSnapshot};
use worth_query_open::HomeConfig;
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

#[derive(WorthEntity)]
#[worth(name = "escape.row")]
pub struct Row {
    pub rank: i64,
}

#[derive(WorthAction)]
#[worth(name = "escape.change", writes(Row::RANK))]
pub struct Change {}

worth_program! {
    pub struct Records;
    name: "escape.records",


    declare: [Row, Change],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

// An action's work is platform-owned and unbounded: its budget may not reach
// a caller, who would pass it on as both the operator ceiling and a job's
// budget.
pub fn escape(
    draft: &mut Draft<'_, Records, Change>,
    config: HomeConfig,
    pin: &PinnedSnapshot<Records>,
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
    if let Some(unbounded) = escaped {
        let _config = config.execution(worth_query_open::ExecutionProfile { managed_jobs: unbounded, ..Default::default() });
        let _job = pin.compute_job(unbounded, CancellationSource::new().token())?;
    }
    Ok(())
}

fn main() {}
