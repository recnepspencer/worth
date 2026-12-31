//! Two independent claims over a base. Both later ranks inspect the strict
//! prefix. Only the final writer sees the closed group of published claims.
use super::fixture::{config, principal, Ordinal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Footprint, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthGroup, WorthProducer, WorthSchema, WorthShared,
};
use worth_query_host::{
    Acted, ChargedBytes, Error, Home, ProducerStop, RamDisk, RamMedia, Run, SnapshotRead, Work,
};

#[derive(WorthSchema)]
#[worth(entity = "balance.book")]
pub struct Book {
    pub basis: u64,
    pub refresh: u64,
}
#[derive(WorthSchema)]
#[worth(entity="balance.step", disclosed_with=Book)]
pub struct Step {
    pub book: EntityRef<Book>,
    pub position: u64,
    pub amount: u64,
}
#[derive(WorthSchema)]
#[worth(entity="balance.entry", disclosed_with=Book, via=book, local_key=Ordinal)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub bucket: u64,
    pub position: u64,
    pub amount: u64,
}
#[derive(WorthGroup)]
#[worth(group="balance.bucket", groups(Entry by (Entry::BUCKET)))]
pub struct Bucket;

#[derive(WorthBinaryValue)]
#[worth(namespace = "balance.closed")]
pub struct Closed {
    basis: u64,
    entries: Vec<(u64, u64)>,
}
impl WorthShared for Closed {
    type Output = Option<u64>;
    const VERSION: u16 = 1;
}
fn total(input: &Closed, work: &Work) -> Result<Option<u64>, ProducerStop> {
    if input.basis == 99 {
        // Even a swallowed budget stop cannot answer the outer writer.
        work.charge(1, ChargedBytes::ZERO)?;
        assert!(work.charge(u64::MAX, ChargedBytes::ZERO).is_err());
        return Ok(Some(999));
    }
    work.charge(7, ChargedBytes::ZERO)?;
    Ok((input.basis != 0).then(|| {
        input
            .entries
            .iter()
            .map(|(n, amount)| (n + 1) * amount)
            .sum::<u64>()
            * input.basis
    }))
}

#[derive(WorthProducer)]
#[worth(producer="balance.claim", subject=Step, output=u64, emits(Entry),
    reads(Step::{POSITION, AMOUNT}), rank=Step::POSITION, owner=Step::BOOK)]
pub struct Claim;

#[derive(WorthProducer)]
#[worth(producer="balance.review", subject=Step, output=u64, shares(Closed),
    reads(Step::{POSITION,BOOK}, Book::{BASIS,REFRESH}), uses_earlier(Claim),
    rank=Step::POSITION, owner=Step::BOOK)]
pub struct Review;

#[derive(WorthProducer)]
#[worth(producer="balance.publish", subject=Bucket, output=u64, shares(Closed),
    reads(Entry::{POSITION, AMOUNT}, Book::{BASIS,REFRESH}))]
pub struct Publish;
#[derive(WorthAction)]
#[worth(action = "balance.edit", writes(Book, Step))]
pub struct Edit {}
worth_program! {
    pub struct Ledger;
    name:"balance.ledger", entities:[Book,Step,Entry], actions:[Edit], producers:[Claim, Review, Publish],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn builder(disk: &RamDisk) -> worth_query_host::HomeBuilder<Ledger> {
    ledger(disk, config(), false)
}

fn ledger(
    disk: &RamDisk,
    cfg: worth_query_host::HomeConfig,
    check_cost: bool,
) -> worth_query_host::HomeBuilder<Ledger> {
    Home::<Ledger>::builder(RamMedia::new(disk), cfg)
        .footprint(Step::POSITION, |position| {
            if position == 0 || position >= 10 {
                Footprint::All
            } else {
                Footprint::Keys(vec![position])
            }
        })
        .produce_rows::<Claim>(|r, step, rows| {
            let position = r.field(step, Step::POSITION)?;
            let amount = r.field(step, Step::AMOUNT)?;
            if position < 10 {
                rows.put(
                    Ordinal(0),
                    NewEntry {
                        bucket: 1,
                        position,
                        amount,
                    },
                )?;
            }
            Ok(amount)
        })
        .produce::<Review>(move |r, step| {
            if r.field(step, Step::POSITION)? < 10 {
                return Ok(0);
            }
            let book = r.field(step, Step::BOOK)?;
            let basis = r.field(book, Book::BASIS)?;
            r.field(book, Book::REFRESH)?;
            let mut entries = Vec::new();
            for prior in r.earlier().subjects()? {
                let position = r.field(prior, Step::POSITION)?;
                if position < 10 {
                    entries.push((position, r.earlier().output::<Claim>(prior)?.unwrap()));
                }
            }
            let answer = read_total(r, Closed { basis, entries }, check_cost);
            Ok(answer.unwrap_or(Some(999)).unwrap_or_default())
        })
        .produce::<Publish>(move |r, group| {
            let basis = r.field(group.owner(), Book::BASIS)?;
            r.field(group.owner(), Book::REFRESH)?;
            let mut entries = Vec::new();
            for entry in r.members(&group)? {
                entries.push((
                    r.field(entry, Entry::POSITION)?,
                    r.field(entry, Entry::AMOUNT)?,
                ));
            }
            entries.sort_unstable();
            Ok(read_total(r, Closed { basis, entries }, check_cost)?.unwrap_or_default())
        })
}
fn open(disk: &RamDisk) -> Home<Ledger> {
    builder(disk).shared_eval::<Closed>(total).open().unwrap().0
}
#[test]
fn missing_or_duplicate_calculations_refuse_open() {
    let disk = RamDisk::new();
    assert!(matches!(
        builder(&disk).open(),
        Err(Error::RecipeBinding {
            recipe: "balance.closed"
        })
    ));
    assert!(builder(&disk)
        .shared_eval::<Closed>(total)
        .shared_eval::<Closed>(total)
        .open()
        .is_err());
}

#[test]
fn both_prefixes_and_the_final_group_share_one_closed_answer() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let ((book, first, second, readers), _) = s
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
            Ok((book, step(1, 2)?, step(2, 3)?, [step(10, 0)?, step(11, 0)?]))
        })
        .and_then(Acted::executed)
        .unwrap();
    let check = |home: &Home<Ledger>, expected, attempts| {
        let pin = home.session(who).unwrap().pin().unwrap();
        for reader in readers {
            assert_eq!(pin.produced::<Review>(reader).unwrap(), Some(expected));
        }
        assert_eq!(
            pin.produced::<Publish>(&worth_query_decl::GroupRef::<Bucket>::new(book, (1,)))
                .unwrap(),
            Some(expected)
        );
        assert_eq!(
            home.diagnostics().shared_attempts::<Closed>().unwrap(),
            (attempts, 0)
        );
    };
    check(&home, 23, 1);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(first, Step::AMOUNT, 4))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 27, 2);
    let (third, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Step {
                book,
                position: 3,
                amount: 5,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 47, 3);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.set(second, Step::AMOUNT, 5)?;
        d.set(third, Step::AMOUNT, 3)
    })
    .and_then(Acted::executed)
    .unwrap();
    check(&home, 45, 4);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(third))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 33, 5);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::BASIS, 2))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 66, 6);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::REFRESH, 1))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 66, 6);
    drop(s);
    home.checkpoint().unwrap();
    drop(home);
    disk.crash();
    let home = open(&disk);
    let s = home.session(who).unwrap();
    let before = home.diagnostics().settlement_stats::<Review>(None).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::REFRESH, 2))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        home.diagnostics()
            .settlement_stats::<Review>(None)
            .unwrap()
            .since(before)
            .unwrap()
            .settlement
            .executions,
        2
    );
    check(&home, 66, 0);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::BASIS, 0))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 0, 1);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.set(book, Book::REFRESH, 3))
        .and_then(Acted::executed)
        .unwrap();
    check(&home, 0, 1);
    let head = s.pin().unwrap().commit();
    let cancel = worth_query_host::CancellationSource::new();
    cancel.cancel();
    let error = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.limit_settlement(super::fixture::budget(1 << 20, 1 << 20), cancel.token());
            d.set(book, Book::BASIS, 5)
        })
        .and_then(Acted::executed)
        .unwrap_err();
    assert_eq!(
        error.interruption(),
        Some(worth_query_host::Stop::Execution(
            worth_query_host::ExecutionStop::Cancelled
        ))
    );
    assert_eq!(s.pin().unwrap().commit(), head);
    check(&home, 0, 1);
    let mut stopped = 0;
    for _ in 1..=2 {
        let err = s
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                d.limit_settlement(
                    super::fixture::budget(1 << 20, 1 << 20),
                    worth_query_host::CancellationSource::new().token(),
                );
                d.set(book, Book::BASIS, 99)
            })
            .and_then(Acted::executed)
            .unwrap_err();
        assert!(
            matches!(
                err.interruption(),
                Some(worth_query_host::Stop::Execution(
                    worth_query_host::ExecutionStop::BudgetExceeded
                ))
            ),
            "{err:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), head);
        // A stopped leader leaves nothing. A concurrent waiter can lead
        // its own attempt before the wave observes the first stop.
        let (attempts, failures) = home.diagnostics().shared_attempts::<Closed>().unwrap();
        assert!((1..=2).contains(&(failures - stopped)));
        assert_eq!(attempts, 1 + failures);
        stopped = failures;
    }
}

#[derive(WorthProducer)]
#[worth(producer="balance.feedback", subject=Step, output=u64, shares(Closed),
    reads(Step::POSITION), uses_earlier(Publish),rank=Step::POSITION,owner=Step::BOOK)]
pub struct Feedback;
worth_program! {
    pub struct Loop;
    name:"balance.loop", entities:[Book,Step,Entry], actions:[Edit], producers:[Claim,Feedback,Publish],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_final_group_is_never_a_ranked_predecessor() {
    let result = Home::<Loop>::builder(RamMedia::new(&RamDisk::new()), config())
        .footprint(Step::POSITION, |n| Footprint::Keys(vec![n]))
        .shared_eval::<Closed>(total)
        .produce_rows::<Claim>(|_, _, _| Ok(0))
        .produce::<Feedback>(|_, _| Ok(0))
        .produce::<Publish>(|_, _| Ok(0))
        .open();
    let err = result.err().unwrap();
    assert!(matches!(err, Error::ProducerOrder { .. }), "{err:?}");
}

#[test]
fn equal_inputs_are_isolated_by_owner_and_forgotten_on_withdrawal() {
    let home = open(&RamDisk::new());
    let who = principal(&home, "writer", OWNER);
    let s = home.session(who).unwrap();
    let base = |book| Step {
        book,
        position: 0,
        amount: 8,
    };
    let ((left, right, id), _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let mut book = || {
                d.insert(Book {
                    basis: 2,
                    refresh: 0,
                })
            };
            let (left, right) = (book()?, book()?);
            d.insert(base(right))?;
            Ok((left, right, d.insert(base(left))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let check = |expected, attempts| {
        let pin = s.pin().unwrap();
        let value = |book| {
            pin.produced::<Publish>(&worth_query_decl::GroupRef::<Bucket>::new(book, (1,)))
                .unwrap()
        };
        assert_eq!((value(left), value(right)), (expected, Some(16)));
        assert_eq!(
            home.diagnostics().shared_attempts::<Closed>().unwrap(),
            (attempts, 0)
        );
    };
    check(Some(16), 2);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.delete(id))
        .and_then(Acted::executed)
        .unwrap();
    check(None, 2);
    s.act::<Edit, _>(Run::Fresh, who, None, |d| d.insert(base(left)))
        .and_then(Acted::executed)
        .unwrap();
    check(Some(16), 3);
}

use super::fixture::budget;
use worth_query_host::{
    CancellationSource, ExecutionRequestPolicy, ExecutionStop, MeterReading, Stop, Usage,
};

#[derive(WorthProducer)]
#[worth(producer="balance.price", subject=Step, output=u64, shares(Closed),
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

fn read_total<C: worth_query_decl::SettledProducer + worth_query_decl::Shares<Closed>>(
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
