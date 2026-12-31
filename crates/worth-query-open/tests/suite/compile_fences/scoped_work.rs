//! The lawful uses beside the fences on lent work, questions and counters.
use super::declared::*;
use worth_query_decl::lowering::NoRefusal;
use worth_query_decl::{Answer, EntityRef};
use worth_query_host::{
    ChargedBytes, Confined, Demanded, Error, Home, PinnedSnapshot, PreviewSnapshot,
};
use worth_query_open::{ProducerReads, ProducerStop};
use worth_query_ops::JobContext;
use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::{Diagnostics, ProducerStats};

#[test]
fn a_producer_may_read_and_charge_inside_its_lent_work() {
    fn cost(
        reads: &mut ProducerReads<'_, Cost>,
        task: EntityRef<Task>,
    ) -> Result<i64, ProducerStop> {
        reads.with_work(|reads, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            reads.read_field(task, Task::COST)
        })
    }
    let _ = cost;
}

type Price64 = Answer<i64, NoRefusal>;

#[test]
fn a_job_asks_a_declared_recipe_and_the_writer_saves_its_answer() {
    fn ask(
        home: &Home<Jobs>,
        pin: &PinnedSnapshot<Jobs>,
        job: &JobContext<'_, Jobs, PinnedSnapshot<Jobs>>,
        shown: &JobContext<'_, Jobs, PreviewSnapshot<'_, Jobs>>,
        task: EntityRef<Task>,
    ) -> Result<[Price64; 4], Error> {
        Ok([
            pin.with_job(|job| job.ask::<Price>(&task))?,
            job.ask::<Price>(&task)?,
            worth_query_ops::OpsHome::new(home)
                .memo_writer()
                .persist_answer::<Price>(job, &task)?,
            shown.ask::<Price>(&task)?,
        ])
    }
    let _ = ask;
}

#[test]
fn a_recipe_asks_what_it_uses_and_charges_inside_its_lent_work() {
    fn bill(
        c: &Confined<'_, Jobs, Bill>,
        tasks: &[EntityRef<Task>],
    ) -> Result<Vec<Price64>, Demanded<NoRefusal>> {
        c.with_work(|_, work| {
            work.charge(1, ChargedBytes::ZERO)?;
            Ok(())
        })?;
        for task in tasks {
            c.ask::<Price>(task)?;
        }
        c.ask_each::<Price>(tasks)
    }
    let _ = bill;
}

#[test]
fn the_homes_operator_may_sample_a_producer() {
    fn sample(home: &Home<Jobs>, task: EntityRef<Task>) -> Result<ProducerStats, Error> {
        let operator: Diagnostics = worth_query_ops::OpsHome::new(home).diagnostics();
        operator.settlement_stats::<Cost>(Some(task.id()))
    }
    let _ = sample;
}
