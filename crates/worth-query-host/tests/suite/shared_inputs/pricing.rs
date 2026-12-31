use super::*;

use super::super::fixture::budget;
use worth_query_host::{
    CancellationSource, ExecutionRequestPolicy, ExecutionStop, MeterReading, Stop, Usage,
};

#[derive(WorthProducer)]
#[worth(name="balance.price", subject=Step, output=u64, shares(Closed),
    reads(Step::{POSITION,AMOUNT}))]
pub struct Price;

worth_program! {
    pub struct Pricing;
    name:"balance.pricing", entities:[Book,Step], actions:[Edit], producers:[Price],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

const COST: u64 = 10_000;
type Calculation = fn(&Closed, &Work) -> Result<Option<u64>, ProducerStop>;

fn price(q: &Closed, work: &Work) -> Result<Option<u64>, ProducerStop> {
    if q.basis <= 2 {
        work.charge(COST, ChargedBytes::new(200))?;
    } else {
        work.map_ordered(&[4_000, 6_000], |piece, &units| {
            piece.charge(units, ChargedBytes::new(100))
        })?;
    }
    Ok(Some(q.basis))
}

fn metered(q: &Closed, work: &Work) -> Result<Option<u64>, ProducerStop> {
    let spent = Usage {
        units: 6_000,
        bytes: ChargedBytes::new(120),
    };
    let asked = Usage {
        units: COST,
        bytes: ChargedBytes::new(200),
    };
    work.lend(|_| (MeterReading::of_meter(spent, asked).unwrap(), ()))?;
    Ok(Some(q.basis))
}

fn pricing(
    disk: &RamDisk,
    policy: ExecutionRequestPolicy,
    calculate: Calculation,
) -> Home<Pricing> {
    Home::<Pricing>::builder(RamMedia::new(disk), config().workers(policy))
        .shared_eval::<Closed>(calculate)
        .produce::<Price>(|r, step| {
            let position = r.field(step, Step::POSITION)?;
            let basis = r.field(step, Step::AMOUNT)?;
            let input = Closed {
                basis,
                entries: vec![],
            };
            if position == 0 {
                return Ok(r.shared(&input)?.unwrap());
            }
            // Measure each caller independently, then replay its cost alone,
            // exactly as a rehearsal adopting just this node would do.
            let expected = if position == 1 {
                (0, 0, 0)
            } else if position == 3 {
                (6_000, 6_000, 120)
            } else {
                (COST, 6_000, 200)
            };
            Ok(r.with_work(|reads, work| {
                let before = work.ledger();
                let (answer, record) = work.record_cost(|| reads.shared(&input));
                let after = work.ledger();
                assert_eq!(delta(before, after), expected);
                let record = record.unwrap();
                if position == 3 {
                    for (units, bytes, fits) in [
                        (9_999, 200, false),
                        (10_000, 199, false),
                        (10_000, 200, true),
                    ] {
                        work.nested(budget(units, bytes), |slot| {
                            let start = slot.ledger();
                            assert_eq!(
                                slot.replay_cost(&record)?,
                                fits,
                                "units {units}, bytes {bytes}"
                            );
                            assert_eq!(
                                delta(start, slot.ledger()),
                                if fits { expected } else { (0, 0, 0) }
                            );
                            Ok::<_, ProducerStop>(())
                        })?;
                    }
                } else {
                    assert!(work.replay_cost(&record)?);
                }
                assert_eq!(delta(after, work.ledger()), expected);
                answer
            })?
            .unwrap())
        })
        .open()
        .unwrap()
        .0
}

fn policies() -> [ExecutionRequestPolicy; 2] {
    [
        ExecutionRequestPolicy::Serial,
        ExecutionRequestPolicy::Automatic(2.try_into().unwrap()),
    ]
}

#[test]
fn a_discarded_speculative_answer_cannot_fund_its_retry() {
    assert_retry_refuses(price);
}

#[test]
fn a_discarded_meter_reading_cannot_lower_peak_demand_on_retry() {
    assert_retry_refuses(metered);
}

fn assert_retry_refuses(calculate: Calculation) {
    for policy in policies() {
        let home = pricing(&RamDisk::new(), policy, calculate);
        let who = principal(&home, "writer", OWNER);
        let s = home.session(who).unwrap();
        let head = s.pin().unwrap().commit();
        let result = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.limit_settlement(
                    budget(COST + COST / 2, 1 << 20),
                    CancellationSource::new().token(),
                );
                let book = d.insert(Book {
                    basis: 1,
                    refresh: 0,
                })?;
                for amount in [1, 2] {
                    d.insert(Step {
                        book,
                        position: 0,
                        amount,
                    })?;
                }
                Ok(())
            })
            .and_then(Acted::executed);
        let stop = result.err().and_then(|e| e.interruption());
        assert_eq!(
            stop,
            Some(Stop::Execution(ExecutionStop::BudgetExceeded)),
            "{policy:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
    }
}

fn delta(
    before: worth_query_host::WorkLedger,
    after: worth_query_host::WorkLedger,
) -> (u64, u64, u64) {
    (
        after.work_units() - before.work_units(),
        after.span_units() - before.span_units(),
        after.charged_bytes().get() - before.charged_bytes().get(),
    )
}

#[test]
fn only_the_opening_holder_has_paid_whichever_caller_runs_first() {
    assert_reopened_hit(price, 2);
}

#[test]
fn a_reopened_metered_hit_records_both_peaks_for_rehearsal() {
    assert_reopened_hit(metered, 3);
}

fn assert_reopened_hit(calculate: Calculation, new_position: u64) {
    for policy in policies() {
        for holder in [0, 1] {
            let disk = RamDisk::new();
            let home = pricing(&disk, policy, calculate);
            let who = principal(&home, "writer", OWNER);
            let s = home.session(who).unwrap();
            let (pair, _) = s
                .act::<Edit, _>(Run::Fresh, who, None, |d| {
                    let book = d.insert(Book {
                        basis: 1,
                        refresh: 0,
                    })?;
                    let mut insert = |amount| {
                        d.insert(Step {
                            book,
                            position: 0,
                            amount,
                        })
                    };
                    Ok([insert(3)?, insert(4)?])
                })
                .and_then(Acted::executed)
                .unwrap();
            drop(s);
            home.checkpoint().unwrap();
            drop(home);
            disk.crash();
            let home = pricing(&disk, policy, calculate);
            let s = home.session(who).unwrap();
            let other = 1 - holder;
            let basis = [3, 4][holder];
            s.act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.set(pair[holder], Step::POSITION, 1)?;
                d.set(pair[other], Step::POSITION, new_position)?;
                d.set(pair[other], Step::AMOUNT, basis)
            })
            .and_then(Acted::executed)
            .unwrap();
            let pin = s.pin().unwrap();
            for step in pair {
                assert_eq!(pin.produced::<Price>(step).unwrap(), Some(basis));
            }
            assert_eq!(
                home.diagnostics().shared_attempts::<Closed>().unwrap(),
                (0, 0),
                "{policy:?}, holder {holder}"
            );
        }
    }
}

pub(super) fn read_total<
    C: worth_query_decl::SettledProducer + worth_query_decl::lowering::Shares<Closed>,
>(
    r: &mut worth_query_host::ProducerReads<'_, C>,
    input: Closed,
    check_cost: bool,
) -> Result<Option<u64>, ProducerStop> {
    if !check_cost {
        return r.shared(&input);
    }
    r.with_work(|reads, work| {
        let before = work.ledger();
        let answer = reads.shared(&input)?;
        assert_eq!(delta(before, work.ledger()), (7, 7, 0));
        Ok(answer)
    })
}

#[test]
fn each_rank_and_group_pays_once_for_one_execution_under_both_policies() {
    for policy in policies() {
        let home = ledger(&RamDisk::new(), config().workers(policy), true)
            .shared_eval::<Closed>(total)
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "writer", OWNER);
        let s = home.session(who).unwrap();
        let ((book, readers), _) = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let book = d.insert(Book {
                    basis: 1,
                    refresh: 0,
                })?;
                let mut step = |position, amount| {
                    d.insert(Step {
                        book,
                        position,
                        amount,
                    })
                };
                step(0, 10)?;
                step(1, 2)?;
                step(2, 3)?;
                Ok((book, [step(10, 0)?, step(11, 0)?]))
            })
            .and_then(Acted::executed)
            .unwrap();
        let pin = s.pin().unwrap();
        for reader in readers {
            assert_eq!(pin.produced::<Review>(reader).unwrap(), Some(23));
        }
        assert_eq!(
            pin.produced::<Publish>(&worth_query_decl::GroupRef::<Bucket>::new(book, (1,)))
                .unwrap(),
            Some(23)
        );
        assert_eq!(
            home.diagnostics().shared_attempts::<Closed>().unwrap(),
            (1, 0)
        );
    }
}
