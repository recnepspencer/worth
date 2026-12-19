use worth_query_host::{Error, JobContext};

fn save<P>(ctx: &mut JobContext<'_, P>) -> Result<(), Error> {
    let work = ctx.work();
    ctx.checkpoint(b"speculative")?;
    work.check_stop()?;
    Ok(())
}

fn main() {}
