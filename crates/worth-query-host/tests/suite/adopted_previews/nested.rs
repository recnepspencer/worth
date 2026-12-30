//! An answer is saved with everything its causes lead through, wherever the
//! home held it: beside a preview, in memory alone, or on another branch.

use crate::suite::fixture::TurnedDown;
use crate::suite::one_job::{DemandOnce, PersistOnce};
use worth_query_decl::NoRefusal;
use worth_query_host::{Demanded, MemoBudget};

use super::landing::{causes, CAUSES};
use super::*;

/// A door that persists the total of the blanks as `pin` shows them.
type Totals = fn(&Ran, &Home<Mill>, &PinnedSnapshot<Mill>, &[Id]) -> i64;

/// What a cold home knows of the total on `w`'s main: its causes are whole,
/// and an edit of blank 1 reruns that blank's area and the total alone.
fn saved_whole(w: World, totals: Totals) {
    let total = totals(&w.ran, &w.home, &w.maker.pin().unwrap(), &w.ids);
    assert_eq!(w.ran.take(), NONE, "it was saved once already");
    let expected = causes(&w.maker.pin().unwrap(), &w.ids);
    let pin = w.maker.pin().unwrap();
    let side = |at: usize| pin.view(w.ids[at]).unwrap().side;
    let others = side(0) * side(0) + side(2) * side(2);
    drop(pin);
    let (home, maker, ids) = w.reopened::<Mill>();
    let ran = Ran::default();
    let read = || {
        let total = totals(&ran, &home, &maker.pin().unwrap(), &ids);
        (total, ran.take())
    };
    assert_eq!(causes(&maker.pin().unwrap(), &ids), expected);
    assert_eq!(read(), (total, vec![]));
    cut(&maker, MAIN, |d| d.set(ids[1], Blank::SIDE, 7));
    assert_eq!(read(), (others + 49, vec![1, TOTAL]));
}

impl World {
    /// Reads the area of blank `at` into memory, saving nothing.
    fn warm(&self, at: usize) {
        let row = [self.ids[at].id()];
        let pin = self.maker.pin().unwrap();
        pin.ask_once::<Area>(of_area(self.ids[at], &row), |r, _| {
            Ok(self.ran.area(r, (at, self.ids[at]))?)
        })
        .unwrap();
        assert_eq!(self.ran.take(), [at]);
    }

    /// The total as a plain pin of the head reads it, saving nothing.
    fn glance(&self) -> (i64, Vec<usize>) {
        let pin = self.maker.pin().unwrap();
        let total = pin.ask_once::<Total>(of_total(self.ids[0]), |r, _| {
            Ok(self.ran.total::<_, Area>(r, &self.ids)?)
        });
        (total.unwrap(), self.ran.take())
    }
}

#[test]
fn landing_saves_a_child_the_preview_found_in_memory() {
    let w = World::new();
    w.warm(2);
    w.set(w.work, 0, 10);
    assert_eq!(w.review(), (113, vec![0, 1, TOTAL]));
    w.merge();
    assert_eq!(w.read(), (113, vec![]));
    saved_whole(w, Ran::persisted::<_, Area>);
}

#[test]
fn saving_an_answer_a_plain_reading_adopted_saves_its_children() {
    for warmed in [false, true] {
        let w = World::new();
        if warmed {
            w.warm(2);
        }
        w.set(w.work, 0, 10);
        assert_eq!(w.review().0, 113);
        w.merge();
        assert_eq!(w.glance(), (113, vec![]));
        assert_eq!(w.read(), (113, vec![]));
        saved_whole(w, Ran::persisted::<_, Area>);
    }
}

#[test]
fn saving_an_answer_computed_in_memory_saves_its_children() {
    let w = World::new();
    assert_eq!(w.glance(), (14, vec![0, 1, 2, TOTAL]));
    assert_eq!(w.read(), (14, vec![]));
    saved_whole(w, Ran::persisted::<_, Area>);
}

/// The slots of the areas main holds in memory are main's own.
#[test]
fn saving_on_a_fork_saves_the_children_there_and_leaves_its_parent_branch_whole() {
    let w = World::new();
    w.glance();
    let fork = w.maker.branches().create("fork").unwrap();
    w.maker.branches().switch(fork).unwrap();
    assert_eq!(w.read(), (14, vec![TOTAL]));
    causes(&w.maker.pin().unwrap(), &w.ids);
    w.maker.branches().switch(MAIN).unwrap();
    assert_eq!(w.read(), (14, vec![]));
    causes(&w.maker.pin().unwrap(), &w.ids);
    let (home, maker, ids) = w.reopened::<Mill>();
    let ran = Ran::default();
    for branch in [fork, MAIN] {
        cut(&maker, branch, |d| d.set(ids[1], Blank::SIDE, 7));
        maker.branches().switch(branch).unwrap();
        let total = ran.persisted::<_, Area>(&home, &maker.pin().unwrap(), &ids);
        assert_eq!((total, ran.take()), (1 + 49 + 9, vec![1, TOTAL]));
    }
}

/// Nothing is left to save for an area no longer in memory. Saving the total
/// without it would cut its causes short, so both run again.
#[test]
fn an_answer_whose_child_left_memory_runs_again_to_be_saved() {
    let w = World::with(config().memo_budget(MemoBudget::entries(4.try_into().unwrap())));
    assert_eq!(w.glance(), (14, vec![0, 1, 2, TOTAL]));
    // Area 0 was used longest ago.
    let row = [w.ids[2].id()];
    let pin = w.maker.pin().unwrap();
    pin.ask_once::<Area>(Reading::for_rows(b"other", &row), |r, _| {
        Ok(w.ran.area(r, (2, w.ids[2]))?)
    })
    .unwrap();
    drop(pin);
    w.ran.take();
    assert_eq!(w.read(), (14, vec![0, TOTAL]));
    saved_whole(w, Ran::persisted::<_, Area>);
}

/// However few answers the budget has room for, a typed reading is saved with
/// all three areas or not at all.
#[test]
fn a_typed_reading_is_saved_whole_or_not_at_all_whatever_the_budget() {
    for (below_another, warmed) in [(false, true), (true, true), (true, false)] {
        let mut whole = Vec::new();
        for entries in 1..=9 {
            let budget = MemoBudget::entries(entries.try_into().unwrap());
            let w = World::with(config().memo_budget(budget));
            let pin = w.maker.pin().unwrap();
            let totals: Totals = match below_another {
                true => Ran::persisted::<_, Area>,
                false => appraised,
            };
            if warmed && below_another {
                w.glance();
            } else if warmed {
                pin.demand::<Appraise>(of_total(w.ids[0]), |r, _| {
                    Ok(w.ran.total::<_, Area>(r, &w.ids)?)
                })
                .unwrap();
            }
            let outer = Reading::for_rows(b"outer", &[]);
            let total = if below_another {
                (w.home).persist::<Appraise>(&pin, outer, |r, _| {
                    let total = r.produce::<Total>(of_total(w.ids[0]), |r, _| {
                        Ok(w.ran.total::<_, Area>(r, &w.ids)?)
                    });
                    total.map_err(Demanded::widen)
                })
            } else {
                Ok(appraised(&w.ran, &w.home, &pin, &w.ids))
            };
            assert_eq!(total.unwrap(), 14);
            let why = pin.why_derived(w.ids[0], Blank::TOTAL, CAUSES).unwrap();
            whole.push(why.is_some());
            drop(pin);
            w.ran.take();
            if why.is_some() {
                saved_whole(w, totals);
            }
        }
        assert_eq!((whole[0], whole[8]), (false, true), "{whole:?}");
        assert!(whole.is_sorted(), "{whole:?}");
    }
}

/// The home closed and opened again on `disk`, with nothing in memory.
fn again(disk: &RamDisk, home: Home<Mill>, maker: Session<Mill>) -> (Home<Mill>, Session<Mill>) {
    let who = maker.principal();
    drop(maker);
    home.close().unwrap();
    drop(home);
    let home = open::<Mill>(disk, config());
    let maker = home.session(who).unwrap();
    (home, maker)
}

/// The sum of the areas of `ids`, none of which publishes its answer.
fn unpublished<W: WorthProducer<Output = i64, Refusal = NoRefusal>>(
    ran: &Ran,
    (home, maker): (&Home<Mill>, &Session<Mill>),
    ids: &[Id],
) -> (i64, Vec<usize>)
where
    Mill: Declares<Producer, W>,
{
    let sum = Reading::for_rows(b"sum", &[]);
    let total = home.save::<W>(&maker.pin().unwrap(), sum, |r, _| {
        let mut total = 0;
        for (at, &id) in ids.iter().enumerate() {
            let row = [id.id()];
            let area = Reading::for_rows(b"plain", &row);
            total += r.produce::<Area>(area, |r, _| Ok(ran.area(r, (at, id))?))?;
        }
        ran.0.borrow_mut().push(TOTAL);
        Ok(total)
    });
    (total.unwrap(), ran.take())
}

/// Whether the parent branch's answers are still those computed there or were
/// read back from its slots, and whether or not the children are of the same
/// producer.
#[test]
fn saving_on_a_fork_saves_children_that_publish_nothing() {
    fn check<W: WorthProducer<Output = i64, Refusal = NoRefusal>>(reopened: bool)
    where
        Mill: Declares<Producer, W>,
    {
        let w = World::new();
        let ran = Ran::default();
        let first = unpublished::<W>(&ran, (&w.home, &w.maker), &w.ids);
        assert_eq!(first, (14, vec![0, 1, 2, TOTAL]));
        let disk = w.disk.clone();
        let (mut home, mut maker, ids) = (w.home, w.maker, w.ids);
        if reopened {
            (home, maker) = again(&disk, home, maker);
            for (at, &id) in ids.iter().enumerate() {
                let row = [id.id()];
                let area = Reading::for_rows(b"plain", &row);
                let pin = maker.pin().unwrap();
                pin.ask_once::<Area>(area, |r, _| Ok(ran.area(r, (at, id))?))
                    .unwrap();
            }
            let read = unpublished::<W>(&ran, (&home, &maker), &ids);
            assert_eq!(read, (14, vec![]));
        }
        let fork = maker.branches().create("fork").unwrap();
        maker.branches().switch(fork).unwrap();
        let read = unpublished::<W>(&ran, (&home, &maker), &ids);
        assert_eq!(read, (14, vec![TOTAL]), "reopened: {reopened}");
        let (home, maker) = again(&disk, home, maker);
        cut(&maker, fork, |d| d.set(ids[1], Blank::SIDE, 7));
        maker.branches().switch(fork).unwrap();
        let read = unpublished::<W>(&ran, (&home, &maker), &ids);
        assert_eq!(read, (1 + 49 + 9, vec![1, TOTAL]), "reopened: {reopened}");
    }
    for reopened in [false, true] {
        check::<Total>(reopened);
        check::<Area>(reopened);
    }
}

/// A refusal the total handles drops the area computed on the way to it, so
/// the total is not saved as if its causes were whole.
#[test]
fn a_reading_that_handled_a_refusal_is_not_saved_without_what_it_dropped() {
    let w = World::new();
    let pin = w.maker.pin().unwrap();
    let outer = Reading::for_rows(b"outer", &[]);
    let row = [w.ids[1].id()];
    let total = (w.home).persist::<Appraise>(&pin, outer, |r, _| {
        let total = r.produce::<Total>(of_total(w.ids[0]), |r, _| {
            let refused = r.produce::<Appraise>(Reading::for_rows(b"inner", &[]), |r, _| {
                let area = of_area(w.ids[1], &row);
                r.produce::<Area>(area, |r, _| Ok(w.ran.area(r, (1, w.ids[1]))?))
                    .map_err(Demanded::widen)?;
                Err(Demanded::Refused(TurnedDown::Because { code: 1 }))
            });
            assert!(matches!(refused, Err(Demanded::Refused(_))), "{refused:?}");
            Ok(5)
        });
        total.map_err(Demanded::widen)
    });
    assert_eq!(total.unwrap(), 5);
    let why = pin.why_derived(w.ids[0], Blank::TOTAL, CAUSES).unwrap();
    assert!(why.is_none(), "{why:?}");
}
