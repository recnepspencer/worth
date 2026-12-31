//! Two independent claims over a base. Both later ranks inspect the strict
//! prefix. Only the final writer sees the closed group of published claims.
use super::fixture::{config, principal, Ordinal, OWNER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, Footprint, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthEntity, WorthGroup, WorthProducer, WorthShared,
};
use worth_query_host::{
    Acted, ChargedBytes, Error, Home, ProducerStop, RamDisk, RamMedia, Run, Work,
};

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
#[worth(name="balance.feedback", subject=Step, output=u64, shares(Closed),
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

mod pricing;
use pricing::read_total;
