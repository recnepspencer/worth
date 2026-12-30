#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_host::{Home, JobContext, PinnedSnapshot, Reading};

/// A memo is demanded by a job, whose work its callback is handed.
fn demands(home: &Home<Jobs>, pin: &PinnedSnapshot<Jobs>, job: &JobContext<'_, Jobs>) {
    let whole = Reading::whole_tables(b"whole");
    let _ = pin.produce::<Cost>(whole, |_, _| Ok(1));
    let _ = pin.try_produce::<Cost>(whole, |_, _| Ok(1));
    let _ = home.produce_persisted::<Cost>(pin, whole, |_, _| Ok(1));
    let _ = job.produce::<Cost>(whole, |_| Ok(1));
}

fn main() {}
