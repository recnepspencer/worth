use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthObservedChannel, WorthSchema,
};
use worth_query_host::{Draft, Session};

#[derive(WorthObservedChannel)]
#[worth(observed = "cell.health", max_entries = 1, max_bytes = 64, stale_after_micros = 1)]
struct Health(bool);

#[derive(WorthSchema)]
#[worth(entity = "cell.job")]
struct Job { ready: bool }

#[derive(WorthAction)]
#[worth(action = "cell.schedule", writes(Job))]
struct Schedule {}

worth_program! {
    struct Cell;
    name: "cell.program", entities: [Job], actions: [Schedule],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn attempt(session: &Session<Cell>, draft: &mut Draft<'_, Cell, Schedule>) {
    let _ = session.report::<Health>(1, Health(true));
    let _ = session.observed::<Health>(session.principal());
    let _ = draft.require_fresh::<Health>(session.principal());
}

fn main() {}
