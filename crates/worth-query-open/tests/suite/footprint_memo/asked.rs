//! Questions that ask questions, through admission, publication and reopen:
//! a changed read stops at the first equal answer, and whatever ended,
//! revoked or evicted a child leaves nothing half kept.
use super::{principal, Error, Home, MemoBudget};
use crate::suite::fixture::{
    budget, config, entrant, grant, packed, unpacked, Interlude, TurnedDown, OWNER, SCOPE,
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy,
    Reply::{Answered, Declined},
    WorthBinaryValue, WorthEntity,
};

use worth_query_host::{ChargedBytes, Demanded, GrantTarget, RawBytes, Reads, Session, MAIN};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::ReadHeadOpsExt;

mod conformance;
mod recall;
mod retention;

#[derive(WorthEntity)]
#[worth(name = "tariff.good")]
pub struct Good {
    pub weight: i64,
    pub note: i64,
}

type Id = EntityRef<Good>;
type Reply = worth_query_decl::Reply<u64, TurnedDown>;

#[derive(Clone, Debug, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "tariff.quoting")]
#[repr(u8)]
pub enum Quoting {
    /// The weight in tens. A negative weight is declined. The number tells
    /// apart questions of one good.
    Band(Id, u32) = 1,
    /// The same through this many questions, each asked by the last.
    Through(Id, u32) = 2,
    /// The same, and a band of its own beside each of them.
    Spread(Id, u32) = 3,
    /// The band of the good this one's band chooses.
    Chosen(Id, Vec<Id>) = 4,
    /// Five thousand bands: one of the first good, all others of the second.
    Wide(Id, Id) = 5,
    /// Itself.
    Round = 6,
    /// Overspends its work and answers as though it had not.
    Deaf = 7,
    /// The same, once it knows a band.
    DeafAfter(Id) = 8,
    /// How many of these goods there are.
    Present(Vec<Id>) = 9,
    /// The [`packed`] question, asked twice.
    Twice(RawBytes) = 10,
    /// Ask the other good while this one weighs one.
    Ring(Id, Id) = 11,
}

#[worth_query_decl::question(name = "tariff.quote", question = Quoting, output = u64, refusal = TurnedDown, uses(Quote),)]
pub struct Quote;

#[derive(Clone, Debug, Eq, PartialEq, worth_query_decl::WorthBinaryValue)]
#[worth(name = "tariff.op")]
#[repr(u8)]
pub enum TariffOp {
    InsertGoods { count: u32 } = 1,
    SetWeight { good: Id, weight: i64 } = 2,
    SetNote { good: Id, note: i64 } = 3,
    DeleteGood { good: Id } = 4,
}

#[worth_query_host::action(name = "tariff.edit", writes(Good))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Tariff, Edit>,
    ops: worth_query_decl::BoundedVec<TariffOp, 4096>,
) -> Result<worth_query_decl::BoundedVec<Id, 65536>, Error> {
    let mut out = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            TariffOp::InsertGoods { count } => {
                for _ in 0..count {
                    out.push(d.insert(Good { weight: 0, note: 0 })?);
                }
            }
            TariffOp::SetWeight { good, weight } => d.set(good, Good::WEIGHT, weight)?,
            TariffOp::SetNote { good, note } => d.set(good, Good::NOTE, note)?,
            TariffOp::DeleteGood { good } => d.delete(good)?,
        }
    }
    Ok(worth_query_decl::BoundedVec::new(out)?)
}

worth_program! {
    pub struct Tariff;
    name: "tariff",

    declare: [Good, Edit, Quote],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// What ran, each by its good and number, and where a band may be held.
#[derive(Clone, Default)]
struct Ran {
    log: Arc<Mutex<Vec<(Option<Id>, u32)>>>,
    hold: Interlude,
}

/// Far more than any test lends its work.
const EXCESS: u64 = 1 << 40;

fn quote(
    c: &Reads<'_, Tariff, Quote>,
    asked: &Quoting,
    ran: &Ran,
) -> Result<u64, Demanded<TurnedDown>> {
    let (good, number) = match asked {
        Quoting::Band(id, number) | Quoting::Through(id, number) | Quoting::Spread(id, number) => {
            (Some(*id), *number)
        }
        Quoting::Chosen(id, _)
        | Quoting::Wide(id, _)
        | Quoting::DeafAfter(id)
        | Quoting::Ring(id, _) => (Some(*id), 1),
        Quoting::Round | Quoting::Deaf | Quoting::Present(_) | Quoting::Twice(_) => (None, 0),
    };
    ran.log.lock().unwrap().push((good, number));
    let given = |answer: Reply| match answer {
        Answered(band) => Ok(band),
        Declined(refusal) => Err(Demanded::Refused(refusal)),
    };
    let ask = |asked| given(c.ask::<Quote>(&asked)?);
    let deaf = |answer| {
        let over: Result<(), Demanded<TurnedDown>> =
            c.with_work(|_, work| Ok(work.charge(EXCESS, ChargedBytes::ZERO)?));
        assert!(over.is_err());
        Ok(answer)
    };
    match asked {
        Quoting::Band(id, _) | Quoting::Through(id, 0) | Quoting::Spread(id, 0) => {
            let weight = c.field(*id, Good::WEIGHT)?.present();
            let weight =
                weight.ok_or_else(|| worth_query_host::Error::not_found_entity(id.id()))?;
            ran.hold.pause();
            c.with_work(|_, work| {
                if weight == -99 {
                    assert!(work.charge(u64::MAX, ChargedBytes::ZERO).is_err());
                }
                u64::try_from(weight)
                    .map(|weight| weight / 10)
                    .map_err(|_| {
                        let code = u32::try_from(weight.unsigned_abs()).unwrap();
                        Demanded::Refused(TurnedDown::Because { code })
                    })
            })
        }
        Quoting::Through(id, depth) => ask(Quoting::Through(*id, depth - 1)),
        Quoting::Spread(id, depth) => {
            let both = [Quoting::Spread(*id, depth - 1), Quoting::Band(*id, *depth)];
            let mut answers = c.ask_each::<Quote>(&both)?.into_iter().map(given);
            let band = answers.next().unwrap()?;
            assert_eq!(answers.next().unwrap()?, band);
            Ok(band)
        }
        Quoting::Chosen(id, choices) => {
            let choice = ask(Quoting::Band(*id, 0))?;
            ask(Quoting::Band(choices[choice as usize], 0))
        }
        Quoting::Wide(one, others) => {
            let good = |n| if n == 2_500 { *one } else { *others };
            let bands: Vec<_> = (0..5_000).map(|n| Quoting::Band(good(n), n)).collect();
            c.ask_each::<Quote>(&bands)?.into_iter().map(given).sum()
        }
        Quoting::Ring(here, other) => match c.field(*here, Good::WEIGHT)?.present() {
            Some(1) => ask(Quoting::Ring(*other, *here)),
            _ => Ok(0),
        },
        Quoting::Round => ask(Quoting::Round),
        Quoting::Deaf => deaf(9),
        Quoting::DeafAfter(id) => deaf(ask(Quoting::Band(*id, 0))?),
        Quoting::Present(goods) => goods
            .iter()
            .try_fold(0, |n, id| Ok(n + u64::from(c.exists(*id)?))),
        Quoting::Twice(asked) => {
            let first = ask(unpacked(asked))?;
            assert_eq!(ask(unpacked(asked))?, first);
            Ok(first)
        }
    }
}

impl Ran {
    fn open(&self, disk: &RamDisk, config: HomeConfig) -> Home<Tariff> {
        let ran = self.clone();
        worth_query_open::HomeBuilder::<Tariff>::new(RamMedia::new(disk), config)
            .bind_recipe::<Quote>(move |c, asked| quote(c, asked, &ran))
            .open()
            .unwrap()
            .0
    }

    /// The numbers of what ran since the last call, in order.
    fn take(&self) -> Vec<u32> {
        let ran = std::mem::take(&mut *self.log.lock().unwrap());
        ran.into_iter().map(|(_, number)| number).collect()
    }
}

fn entries(kept: usize) -> HomeConfig {
    config().memo_budget(MemoBudget::entries(kept.try_into().unwrap()))
}

fn world(kept: usize) -> (Ran, Home<Tariff>, Session<Tariff>) {
    let ran = Ran::default();
    let home = ran.open(&RamDisk::new(), entries(kept));
    let s = home.session(principal(&home, "editor", OWNER)).unwrap();
    (ran, home, s)
}

fn act(s: &Session<Tariff>, ops: Vec<TariffOp>) -> Vec<Id> {
    s.act(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    })
    .unwrap()
    .to_vec()
}

/// Goods that weigh nothing.
fn goods(s: &Session<Tariff>, count: usize) -> Vec<Id> {
    act(
        s,
        vec![TariffOp::InsertGoods {
            count: count as u32,
        }],
    )
}

fn weigh(s: &Session<Tariff>, good: Id, weight: i64) {
    act(s, vec![TariffOp::SetWeight { good, weight }]);
}

fn ask(s: &Session<Tariff>, asked: &Quoting) -> Reply {
    s.pin().unwrap().demand::<Quote>(asked).unwrap()
}

/// `asked` in a job that may spend `units`, or that was cancelled before it
/// began when there are none.
fn bounded(s: &Session<Tariff>, asked: &Quoting, units: u64) -> Result<(Reply, u64), Error> {
    let stop = CancellationSource::new();
    if units == 0 {
        stop.cancel();
    }
    let pin = s.pin()?;
    let job = pin.compute_job(budget(units.max(1), 1 << 24), stop.token())?;
    let asked = job.run(|job| {
        let answer = job.ask::<Quote>(asked)?;
        Ok((answer, job.work().ledger().work_units()))
    })?;
    Ok(asked.0)
}

const NOTHING: [u32; 0] = [];
const BECAUSE_NINE: Reply = Declined(TurnedDown::Because { code: 9 });

#[test]
fn a_changed_leaf_stops_at_an_equal_answer_and_crosses_every_ancestor_past_it() {
    let (ran, _home, s) = world(32);
    let good = goods(&s, 1)[0];
    let asked = Quoting::Through(good, 2);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [2, 1, 0]);
    act(&s, vec![TariffOp::SetNote { good, note: 7 }]);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), NOTHING);
    weigh(&s, good, 7);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [0]);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), NOTHING);
    weigh(&s, good, 12);
    assert_eq!(ask(&s, &asked), Answered(1));
    // Checking met the difference at the leaf, then ran what rests on it.
    assert_eq!(ran.take(), [0, 1, 2]);
    s.with(Edit {
        ops: worth_query_decl::BoundedVec::new(vec![TariffOp::SetWeight { good, weight: 30 }])
            .unwrap(),
    })
    .and_then(|staged| {
        staged.into_inspected(|_, head| {
            assert_eq!(head.demand::<Quote>(&asked)?, Answered(3));
            Ok(())
        })
    })
    .unwrap();
    assert_eq!(ran.take(), [0, 1, 2]);
    assert_eq!(ask(&s, &asked), Answered(1));
    assert_eq!(ran.take(), NOTHING);
}

/// Checking never recurses, and a recipe that does moves to a fresh stack.
#[test]
fn a_thousand_nested_questions_settle_warm_and_cold() {
    for (asked, whole) in [
        (Quoting::Through as fn(Id, u32) -> Quoting, 1_001),
        (Quoting::Spread, 2_001),
    ] {
        let disk = RamDisk::new();
        let ran = Ran::default();
        let home = ran.open(&disk, entries(4_096));
        let who = principal(&home, "editor", OWNER);
        let s = home.session(who).unwrap();
        let good = goods(&s, 1)[0];
        let asked = asked(good, 1_000);
        weigh(&s, good, -9);
        let saved = home.persist::<Quote>(&s.pin().unwrap(), &asked).unwrap();
        assert_eq!(saved, BECAUSE_NINE);
        let first = ran.take().len();
        assert_eq!(ask(&s, &asked), BECAUSE_NINE);
        assert_eq!(ran.take(), NOTHING);
        drop(s);
        home.close().unwrap();
        drop(home);
        let home = ran.open(&disk, entries(4_096));
        let s = home.session(who).unwrap();
        assert_eq!(ask(&s, &asked), BECAUSE_NINE);
        assert_eq!(
            ran.take(),
            NOTHING,
            "a declined answer is saved like any other"
        );
        weigh(&s, good, 95);
        assert_eq!(ask(&s, &asked), Answered(9));
        assert_eq!((first, ran.take().len()), (whole, whole));
        weigh(&s, good, 97);
        assert_eq!(ask(&s, &asked), Answered(9));
        assert_eq!(ran.take().len(), whole - 1_000, "only what read the weight");
    }
}

#[test]
fn a_replaced_choice_is_never_asked_about_the_one_it_replaced() {
    let (ran, _home, s) = world(32);
    let ids = goods(&s, 3);
    weigh(&s, ids[2], 37);
    let asked = Quoting::Chosen(ids[0], vec![ids[1], ids[2]]);
    assert_eq!(ask(&s, &asked), Answered(0));
    ran.take();
    act(
        &s,
        vec![
            TariffOp::DeleteGood { good: ids[1] },
            TariffOp::SetWeight {
                good: ids[0],
                weight: 10,
            },
        ],
    );
    assert_eq!(ask(&s, &asked), Answered(3));
    let old = Some(ids[1]);
    assert!(!ran.log.lock().unwrap().iter().any(|(id, _)| *id == old));
}

#[test]
fn a_question_that_asks_itself_and_one_past_the_limit_are_refused() {
    let (_ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let pin = s.pin().unwrap();
    assert!(matches!(
        pin.demand::<Quote>(&Quoting::Round),
        Err(ref e) if e.code() == "HOST_MEMO_CYCLE"));
    let large = Quoting::Present(vec![good; 256]);
    assert!(matches!(
        pin.demand::<Quote>(&large),
        Err(ref e) if e.code() == "HOST_QUESTION_TOO_LARGE"));
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .memo_stats()
            .unwrap()
            .resident,
        0
    );
}

mod child_reuse;
