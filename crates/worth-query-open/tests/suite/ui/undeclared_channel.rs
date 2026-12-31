use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthObservedChannel, WorthEntity};
use worth_query_decl::lowering::{WorthAction, WorthObservedChannel, WorthEntity};
use worth_query_host::{Draft, Session};
use worth_query_ops::{OpsDraftAdvancedExt, OpsSessionExt};

#[derive(WorthObservedChannel)]
#[worth(name = "cell.health", max_entries = 1, max_bytes = 64, stale_after_micros = 1)]
struct Health(bool);

#[derive(WorthEntity)]
#[worth(name = "cell.job")]
struct Job { ready: bool }

#[derive(WorthAction)]
#[worth(name = "cell.schedule", writes(Job))]
struct Schedule {}

worth_program! {
    struct Cell;
    name: "cell.program",

    declare: [Job, Schedule],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn attempt(session: &Session<Cell>, draft: &mut Draft<'_, Cell, Schedule>) {
    let _ = session.report::<Health>(1, Health(true));
    let _ = session.observed::<Health>(session.principal());
    let _ = draft.require_fresh::<Health>(session.principal());
}

fn main() {}
