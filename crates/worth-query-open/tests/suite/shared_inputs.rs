//! Two independent claims over a base. Both later ranks inspect the strict
//! prefix. Only the final writer sees the closed group of published claims.
use super::fixture::{config, principal, Ordinal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Footprint, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity, WorthGroup, WorthProducer, WorthShared,
};
use worth_query_host::MeterReading;
use worth_query_host::{Acted, ChargedBytes, Home, Run, SnapshotRead, Work};
use worth_query_open::{ProducerStop, RamDisk, RamMedia};
use worth_query_ops::OpsDraftAdvancedExt;

#[derive(WorthEntity)]
#[worth(name = "balance.book")]
pub struct Book {
    pub basis: u64,
    pub refresh: u64,
}
#[derive(WorthEntity)]
#[worth(name="balance.step", disclosed_with=Book)]
pub struct Step {
    pub book: EntityRef<Book>,
    pub position: u64,
    pub amount: u64,
}
#[derive(WorthEntity)]
#[worth(name="balance.entry", disclosed_with=Book, via=book, local_key=Ordinal)]
pub struct Entry {
    pub book: EntityRef<Book>,
    pub bucket: u64,
    pub position: u64,
    pub amount: u64,
}
#[derive(WorthGroup)]
#[worth(name="balance.bucket", groups(Entry by (Entry::BUCKET)))]
pub struct Bucket;

#[derive(WorthBinaryValue)]
#[worth(name = "balance.closed")]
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
#[worth(name="balance.claim", subject=Step, output=u64, emits(Entry),
    reads(Step::{POSITION, AMOUNT}), rank=Step::POSITION, owner=Step::BOOK)]
pub struct Claim;

#[derive(WorthProducer)]
#[worth(name="balance.review", subject=Step, output=u64, shares(Closed),
    reads(Step::{POSITION,BOOK}, Book::{BASIS,REFRESH}), uses_earlier(Claim),
    rank=Step::POSITION, owner=Step::BOOK)]
pub struct Review;

#[derive(WorthProducer)]
#[worth(name="balance.publish", subject=Bucket, output=u64, shares(Closed),
    reads(Entry::{POSITION, AMOUNT}, Book::{BASIS,REFRESH}))]
pub struct Publish;
#[derive(WorthAction)]
#[worth(name = "balance.edit", writes(Book, Step))]
pub struct Edit {}
worth_program! {
    pub struct Ledger;
    name:"balance.ledger", entities:[Book,Step,Entry], actions:[Edit], producers:[Claim, Review, Publish],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn builder(disk: &RamDisk) -> worth_query_open::HomeBuilder<Ledger> {
    ledger(disk, config(), false)
}

fn ledger(
    disk: &RamDisk,
    cfg: worth_query_open::HomeConfig,
    check_cost: bool,
) -> worth_query_open::HomeBuilder<Ledger> {
    worth_query_open::HomeBuilder::<Ledger>::new(RamMedia::new(disk), cfg)
        .bind_footprint(Step::POSITION, 1, |position| {
            if position == 0 || position >= 10 {
                Footprint::All
            } else {
                Footprint::Keys(vec![position])
            }
        })
        .bind_row_producer::<Claim>(|r, step, rows| {
            let position = r.read_field(step, Step::POSITION)?;
            let amount = r.read_field(step, Step::AMOUNT)?;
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
        .bind_producer::<Review>(move |r, step| {
            if r.read_field(step, Step::POSITION)? < 10 {
                return Ok(0);
            }
            let book = r.read_field(step, Step::BOOK)?;
            let basis = r.read_field(book, Book::BASIS)?;
            r.read_field(book, Book::REFRESH)?;
            let mut entries = Vec::new();
            for prior in r.earlier().subjects()? {
                let position = r.read_field(prior, Step::POSITION)?;
                if position < 10 {
                    entries.push((position, r.earlier().output::<Claim>(prior)?.unwrap()));
                }
            }
            let answer = read_total(r, Closed { basis, entries }, check_cost);
            Ok(answer.unwrap_or(Some(999)).unwrap_or_default())
        })
        .bind_producer::<Publish>(move |r, group| {
            let basis = r.read_field(group.owner(), Book::BASIS)?;
            r.read_field(group.owner(), Book::REFRESH)?;
            let mut entries = Vec::new();
            for entry in r.members(&group)? {
                entries.push((
                    r.read_field(entry, Entry::POSITION)?,
                    r.read_field(entry, Entry::AMOUNT)?,
                ));
            }
            entries.sort_unstable();
            Ok(read_total(r, Closed { basis, entries }, check_cost)?.unwrap_or_default())
        })
}
fn open(disk: &RamDisk) -> Home<Ledger> {
    builder(disk).bind_shared::<Closed>(total).open().unwrap().0
}

#[derive(WorthProducer)]
#[worth(name="balance.feedback", subject=Step, output=u64, shares(Closed),
    reads(Step::POSITION), uses_earlier(Publish),rank=Step::POSITION,owner=Step::BOOK)]
pub struct Feedback;
worth_program! {
    pub struct Loop;
    name:"balance.loop", entities:[Book,Step,Entry], actions:[Edit], producers:[Claim,Feedback,Publish],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

use super::fixture::budget;
use worth_query_host::Usage;
use worth_query_open::ExecutionRequestPolicy;
use worth_query_ops::CancellationSource;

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
    worth_query_open::HomeBuilder::<Pricing>::new(RamMedia::new(disk), config().workers(policy))
        .bind_shared::<Closed>(calculate)
        .bind_producer::<Price>(|r, step| {
            let position = r.read_field(step, Step::POSITION)?;
            let basis = r.read_field(step, Step::AMOUNT)?;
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

fn assert_retry_refuses(calculate: Calculation) {
    for policy in policies() {
        let home = pricing(&RamDisk::new(), policy, calculate);
        let who = principal(&home, "writer", OWNER);
        let s = home.session(who).unwrap();
        let head = s.pin().unwrap().commit();
        let result = s
            .act(Run::fresh(who, Edit {}), |d, _| {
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
            Some(worth_query_host::Interruption::BudgetExceeded),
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

fn assert_reopened_hit(calculate: Calculation, new_position: u64) {
    for policy in policies() {
        for holder in [0, 1] {
            let disk = RamDisk::new();
            let home = pricing(&disk, policy, calculate);
            let who = principal(&home, "writer", OWNER);
            let s = home.session(who).unwrap();
            let (pair, _) = s
                .act(Run::fresh(who, Edit {}), |d, _| {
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
            worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
            drop(home);
            disk.crash();
            let home = pricing(&disk, policy, calculate);
            let s = home.session(who).unwrap();
            let other = 1 - holder;
            let basis = [3, 4][holder];
            s.act(Run::fresh(who, Edit {}), |d, _| {
                d.set(pair[holder], Step::POSITION, 1)?;
                d.set(pair[other], Step::POSITION, new_position)?;
                d.set(pair[other], Step::AMOUNT, basis)
            })
            .and_then(Acted::executed)
            .unwrap();
            let pin = s.pin().unwrap();
            for step in pair {
                assert_eq!(pin.output::<Price>(step).unwrap(), Some(basis));
            }
            assert_eq!(
                worth_query_ops::OpsHome::new(&home)
                    .diagnostics()
                    .shared_attempts::<Closed>()
                    .unwrap(),
                (0, 0),
                "{policy:?}, holder {holder}"
            );
        }
    }
}

fn read_total<C: worth_query_decl::SettledProducer + worth_query_decl::lowering::Shares<Closed>>(
    r: &mut worth_query_open::ProducerReads<'_, C>,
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

mod isolation;
