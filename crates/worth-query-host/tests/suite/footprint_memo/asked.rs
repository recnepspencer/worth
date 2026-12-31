//! Questions that ask questions, through admission, publication and reopen:
//! a changed read stops at the first equal answer, and whatever ended,
//! revoked or evicted a child leaves nothing half kept.
use super::{principal, Acted, Error, Home, MemoBudget, Run};
use crate::suite::fixture::{
    budget, config, entrant, grant, packed, unpacked, Interlude, TurnedDown, OWNER, SCOPE,
};
use crate::suite::one_job::{AskOnce, SaveOnce};
use std::sync::{Arc, Mutex};
use worth_query_decl::{
    worth_program,
    Answer::{Answered, Declined},
    BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthBinaryValue, WorthProducer,
    WorthQuestion, WorthSchema,
};
use worth_query_host::Stop;
use worth_query_host::{
    CancellationSource, ChargedBytes, Confined, Demanded, ExecutionStop, GrantTarget, HomeConfig,
    RamDisk, RamMedia, RawBytes, Session, MAIN,
};

mod conformance;
mod retention;

#[derive(WorthSchema)]
#[worth(entity = "tariff.good")]
pub struct Good {
    pub weight: i64,
    pub note: i64,
}

type Id = EntityRef<Good>;
type Reply = worth_query_decl::Answer<u64, TurnedDown>;

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "tariff.quoting")]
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
}
impl WorthQuestion for Quoting {}

#[derive(WorthProducer)]
#[worth(producer = "tariff.quote", evaluation = fresh, question = Quoting, output = u64, refusal = TurnedDown, reads(Good::WEIGHT), uses(Quote))]
pub struct Quote;

#[derive(WorthAction)]
#[worth(action = "tariff.edit", writes(Good))]
pub struct Edit {}

worth_program! {
    pub struct Tariff;
    name: "tariff", entities: [Good], actions: [Edit], producers: [Quote],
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
    c: &Confined<'_, Tariff, Quote>,
    asked: &Quoting,
    ran: &Ran,
) -> Result<u64, Demanded<TurnedDown>> {
    let (good, number) = match asked {
        Quoting::Band(id, number) | Quoting::Through(id, number) | Quoting::Spread(id, number) => {
            (Some(*id), *number)
        }
        Quoting::Chosen(id, _) | Quoting::Wide(id, _) | Quoting::DeafAfter(id) => (Some(*id), 1),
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
            let weight = weight.ok_or(Error::NotFound(id.id()))?;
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
        Home::<Tariff>::builder(RamMedia::new(disk), config)
            .recipe::<Quote>(move |c, asked| quote(c, asked, &ran))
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

fn act<T>(
    s: &Session<Tariff>,
    write: impl FnMut(&mut worth_query_host::Draft<'_, Tariff, Edit>) -> Result<T, Error>,
) -> T {
    s.act::<Edit, _>(Run::Fresh, s.principal(), None, write)
        .and_then(Acted::executed)
        .unwrap()
        .0
}

/// Goods that weigh nothing.
fn goods(s: &Session<Tariff>, count: usize) -> Vec<Id> {
    act(s, |d| {
        let good = |_| d.insert(Good { weight: 0, note: 0 });
        (0..count).map(good).collect()
    })
}

fn weigh(s: &Session<Tariff>, good: Id, weight: i64) {
    act(s, |d| d.set(good, Good::WEIGHT, weight));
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
    act(&s, |d| d.set(good, Good::NOTE, 7));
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
    s.preview_act::<Edit, _, _>(
        s.principal(),
        None,
        |d| d.set(good, Good::WEIGHT, 30),
        |(), head| {
            assert_eq!(head.demand::<Quote>(&asked)?, Answered(3));
            Ok(())
        },
    )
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
    act(&s, |d| {
        d.delete(ids[1])?;
        d.set(ids[0], Good::WEIGHT, 10)
    });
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
        Err(Error::CyclicProducerDependency)
    ));
    let large = Quoting::Present(vec![good; 256]);
    assert!(matches!(
        pin.demand::<Quote>(&large),
        Err(Error::QuestionTooLarge)
    ));
    assert_eq!(home.memo_stats().unwrap().resident, 0);
}

#[test]
fn a_stop_at_any_unit_keeps_nothing_and_a_declined_answer_is_kept() {
    for (weight, answer) in [(40, Answered(4)), (-9, BECAUSE_NINE)] {
        let (ran, home, s) = world(32);
        let good = goods(&s, 1)[0];
        weigh(&s, good, weight);
        let asked = Quoting::Through(good, 4);
        let (_, control) = {
            let (_, _home, other) = world(32);
            let good = goods(&other, 1)[0];
            weigh(&other, good, weight);
            bounded(&other, &Quoting::Through(good, 4), 1 << 20).unwrap()
        };
        assert!(control >= 5, "each recipe costs a unit");
        for units in 0..control {
            let stop = bounded(&s, &asked, units).unwrap_err().interruption();
            let expected = match units {
                0 => ExecutionStop::Cancelled,
                _ => ExecutionStop::BudgetExceeded,
            };
            assert_eq!(
                stop,
                Some(Stop::Execution(expected)),
                "{units} of {control}"
            );
            assert_eq!(home.memo_stats().unwrap().resident, 0);
            let stats = home.diagnostics().reading_stats();
            assert_eq!((stats.staged, stats.answer_bytes), (0, 0));
        }
        ran.take();
        let pin = s.pin().unwrap();
        let sample = || {
            home.diagnostics()
                .question_stats::<Quote>(&pin, Some(&asked))
                .unwrap()
        };
        let before = sample();
        assert_eq!(bounded(&s, &asked, control).unwrap().0, answer);
        assert_eq!(ran.take(), [4, 3, 2, 1, 0]);
        assert_eq!(ask(&s, &asked), answer);
        assert_eq!(ran.take(), NOTHING);
        let work = sample()
            .since(before)
            .unwrap()
            .settlement
            .attempts
            .canonical;
        assert_eq!(
            (work.executions, work.declined, work.replays),
            (1, u64::from(weight < 0), 1)
        );
    }
}

#[test]
fn a_recipe_that_hides_its_own_stop_takes_every_answer_it_was_given_with_it() {
    let (ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let pin = s.pin().unwrap();
    let sample = || {
        home.diagnostics()
            .question_stats::<Quote>(&pin, None)
            .unwrap()
    };
    let start = sample();
    for asked in [Quoting::Deaf, Quoting::DeafAfter(good)] {
        let refused = bounded(&s, &asked, 1 << 20).unwrap_err();
        assert_eq!(
            refused.interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        assert_eq!(home.memo_stats().unwrap().resident, 0);
        let stats = home.diagnostics().reading_stats();
        assert_eq!((stats.staged, stats.answer_bytes), (0, 0));
    }
    let attempts = sample().since(start).unwrap().settlement.attempts.canonical;
    assert_eq!(
        (attempts.stopped, attempts.executions, attempts.discarded),
        (2, 1, 1)
    );
    ran.take();
    assert_eq!(ask(&s, &Quoting::Band(good, 0)), Answered(0));
    assert_eq!(ran.take(), [0], "the band was not kept either");
}

#[test]
fn one_of_five_thousand_answers_changes_without_a_look_at_the_others() {
    let (ran, home, s) = world(6_000);
    let ids = goods(&s, 2);
    let asked = Quoting::Wide(ids[0], ids[1]);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take().len(), 5_001);
    let before = home.diagnostics().reading_stats();
    weigh(&s, ids[0], 8);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ran.take(), [2_500]);
    let after = home.diagnostics().reading_stats();
    assert_eq!(after.compared - before.compared, 1);
    assert_eq!(after.marked - before.marked, 2);
}

#[test]
fn an_evicted_leaf_comes_back_alone_and_then_serves_every_branch_cold() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let home = ran.open(&disk, entries(3));
    let who = principal(&home, "editor", OWNER);
    let s = home.session(who).unwrap();
    let ids = goods(&s, 2);
    let asked = Quoting::Through(ids[0], 2);
    assert_eq!(ask(&s, &asked), Answered(0));
    assert_eq!(ask(&s, &Quoting::Band(ids[1], 9)), Answered(0));
    ran.take();
    let saved = home.persist::<Quote>(&s.pin().unwrap(), &asked).unwrap();
    assert_eq!((saved, ran.take()), (Answered(0), vec![0]));
    drop(s);
    home.close().unwrap();
    drop(home);

    let home = ran.open(&disk, entries(32));
    let s = home.session(who).unwrap();
    let steady = || {
        assert_eq!(ask(&s, &asked), Answered(0));
        assert_eq!(ran.take(), NOTHING);
    };
    steady();
    let branch = s.branches().create("other").unwrap();
    s.branches().switch(branch).unwrap();
    weigh(&s, ids[1], 100);
    steady();
    s.branches().switch(MAIN).unwrap();
    s.branches().merge_branch(branch, None, None).unwrap();
    steady();
    s.undo(&s.branch_head().unwrap()).unwrap();
    steady();
}

/// The child answers as before, so its parent would stand. The reader's
/// grant ends while the child is being asked again.
#[test]
fn an_equal_answer_revoked_while_it_was_checked_is_refused_and_leaves_no_trace() {
    let (ran, home, s) = world(32);
    let good = goods(&s, 1)[0];
    let reader = entrant(&home, "reader");
    grant(&home, ("window", reader), OWNER, GrantTarget::Scope(SCOPE));
    let reader = home.session(reader).unwrap();
    let asked = Quoting::Through(good, 1);
    let pin = reader.pin().unwrap();
    assert_eq!(pin.demand::<Quote>(&asked).unwrap(), Answered(0));
    drop(pin);
    weigh(&s, good, 7);
    ran.take();
    let pin = reader.pin().unwrap();
    let trace = || {
        let memo = home.memo_stats().unwrap();
        let stats = home.diagnostics().reading_stats();
        (memo.hits, memo.resident, stats.answer_bytes, stats.staged)
    };
    let before = trace();
    let refused = ran.hold.during(
        || pin.demand::<Quote>(&asked),
        || {
            let window = worth_query_host::grant_named(b"window");
            home.govern(|tx| tx.revoke(GrantTarget::Scope(SCOPE), window))
                .unwrap();
        },
    );
    assert!(
        matches!(refused, Err(Error::ReleaseUnavailable)),
        "{refused:?}"
    );
    assert_eq!(ran.take(), [0], "its parent never ran");
    assert_eq!(trace(), before);
}

#[test]
fn a_declared_question_requires_exactly_one_recipe_at_open() {
    for copies in [0, 2] {
        let disk = RamDisk::new();
        let mut builder = Home::<Tariff>::builder(RamMedia::new(&disk), config());
        for _ in 0..copies {
            builder = builder.recipe::<Quote>(|_, _| Ok(0));
        }
        assert!(matches!(
            builder.open(),
            Err(Error::RecipeBinding {
                recipe: "tariff.quote"
            })
        ));
    }
}

#[test]
fn parent_persists_a_work_refusal_but_cannot_hide_or_save_a_work_stop() {
    let disk = RamDisk::new();
    let ran = Ran::default();
    let config = || {
        entries(16).execution(worth_query_host::ExecutionProfile {
            managed_jobs: budget(1 << 20, 1 << 24),
            ..Default::default()
        })
    };
    let home = ran.open(&disk, config());
    let who = principal(&home, "clerk", OWNER);
    let s = home.session(who).unwrap();
    let good = goods(&s, 1)[0];
    weigh(&s, good, -9);
    let decline = Quoting::Through(good, 1);
    let stop = Quoting::Through(good, 2);
    assert_eq!(
        home.persist::<Quote>(&s.pin().unwrap(), &decline).unwrap(),
        BECAUSE_NINE
    );
    assert_eq!(ran.take(), [1, 0]);
    assert_eq!(ask(&s, &decline), BECAUSE_NINE);
    assert_eq!(ran.take(), NOTHING);
    drop(s);
    home.close().unwrap();
    drop(home);

    let home = ran.open(&disk, config());
    let s = home.session(who).unwrap();
    assert_eq!(ask(&s, &decline), BECAUSE_NINE);
    assert_eq!(ran.take(), NOTHING);
    weigh(&s, good, -99);
    for _ in 0..2 {
        let err = home.persist::<Quote>(&s.pin().unwrap(), &stop).unwrap_err();
        assert_eq!(
            err.interruption(),
            Some(Stop::Execution(ExecutionStop::BudgetExceeded))
        );
        assert!(ran.take().contains(&0));
    }
    drop(s);
    home.close().unwrap();
    drop(home);
    let home = ran.open(&disk, config());
    let s = home.session(who).unwrap();
    assert_eq!(
        s.pin()
            .unwrap()
            .ask::<Quote>(&stop)
            .unwrap_err()
            .interruption(),
        Some(Stop::Execution(ExecutionStop::BudgetExceeded))
    );
    assert!(ran.take().contains(&0));
}
