//! The lawful uses beside the fences on lent work, memo doors and counters.
use super::declared::*;
use worth_query_decl::{EntityRef, NoRefusal};
use worth_query_host::{
    ChargedBytes, Demanded, Diagnostics, Error, Home, JobContext, ProducerReads, ProducerStats,
    ProducerStop, Reading,
};

#[test]
fn a_producer_may_read_and_charge_inside_its_lent_work() {
    fn cost(
        reads: &mut ProducerReads<'_, Cost>,
        task: EntityRef<Task>,
    ) -> Result<i64, ProducerStop> {
        reads.with_work(|reads, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            reads.field(task, Task::COST)
        })
    }
    let _ = cost;
}

#[test]
fn a_job_demands_memos_and_lends_them_its_work() {
    fn demand(home: &Home<Jobs>, job: &JobContext<'_, Jobs>) -> Result<i64, Demanded<NoRefusal>> {
        let whole = Reading::whole_tables(b"whole");
        let resident = job.produce::<Cost>(whole, |_, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            Ok(1)
        })?;
        let durable = home.produce_persisted::<Cost>(job, whole, |memo, _| {
            memo.with_work(|_, work| {
                work.charge(1, ChargedBytes::ZERO)?;
                Ok(1)
            })
        })?;
        Ok(resident + durable)
    }
    let _ = demand;
}

#[test]
fn the_homes_operator_may_sample_a_producer() {
    fn sample(home: &Home<Jobs>, task: EntityRef<Task>) -> Result<ProducerStats, Error> {
        let operator: Diagnostics = home.diagnostics();
        operator.settlement_stats::<Cost>(Some(task.id()))
    }
    let _ = sample;
}
