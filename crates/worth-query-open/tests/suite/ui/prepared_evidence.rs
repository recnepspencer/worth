use worth_query_host::action;

#[action(name = "test.vote", writes(Row), prepared = u64, quorum(ONE, reviewing = inspect))]
fn vote(d: &mut Draft<'_, Model, Vote>, value: &u64) -> Result<(), Error> {
    Ok(())
}

#[action(name = "test.step", writes(Row), fresh_auth(max_age_secs = 60), prepared = u64)]
fn step(d: &mut Draft<'_, Model, Step>, value: &u64) -> Result<(), Error> {
    Ok(())
}

#[action(name = "test.review", writes(Row), basis = reviewed, quorum(ONE, reviewing = inspect))]
fn review(d: &mut Draft<'_, Model, Review>) -> Result<(), Error> {
    Ok(())
}

#[action(name = "test.branch", writes(Row), basis = reviewed, branch_quorum = TEAM)]
fn branch(d: &mut Draft<'_, Model, Branch>) -> Result<(), Error> {
    Ok(())
}

fn main() {}
