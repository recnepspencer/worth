//! An answer is saved with everything its causes lead through, wherever the
//! home held it: beside a preview, in memory alone, or on another branch.

use worth_query_open::MemoBudget;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::landing::{causes, CAUSES};
use super::*;

/// A door that persists the total of the blanks as `pin` shows them.
type Totals = fn(&Home<Mill>, &PinnedSnapshot<Mill>, &[Id]) -> i64;

/// What a cold home knows of the total on `w`'s main: its causes are whole,
/// and an edit of blank 1 reruns that blank's area and the total alone.
fn saved_whole(w: World, totals: Totals) {
    let read = |w: &World| {
        let total = totals(&w.home, &w.maker.pin().unwrap(), &w.ids);
        (total, w.ran.take())
    };
    let (total, ran) = read(&w);
    assert_eq!(ran, NONE, "it was saved once already");
    let pin = w.maker.pin().unwrap();
    let expected = causes(&pin, &w.ids);
    let side = |at: usize| pin.view(w.ids[at]).unwrap().side;
    let others = side(0) * side(0) + side(2) * side(2);
    drop(pin);
    let w = w.reopened::<Mill>();
    assert_eq!(causes(&w.maker.pin().unwrap(), &w.ids), expected);
    assert_eq!(read(&w), (total, vec![]));
    w.set(MAIN, 1, 7);
    assert_eq!(read(&w), (others + 49, vec![1, TOTAL]));
}

impl World {
    /// Reads the area of blank `at` into memory, saving nothing.
    fn warm(&self, at: usize) {
        let pin = self.maker.pin().unwrap();
        pin.once::<Area>(self.ids[at]).unwrap();
        assert_eq!(self.ran.take(), [at]);
    }

    /// The total as a plain pin of the head reads it, saving nothing.
    fn glance(&self) -> (i64, Vec<usize>) {
        let pin = self.maker.pin().unwrap();
        let total = pin.once::<Total>(Totalled::Areas(self.ids.clone()));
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
    saved_whole(w, Mill::saved);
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
        saved_whole(w, Mill::saved);
    }
}

#[test]
fn saving_an_answer_computed_in_memory_saves_its_children() {
    let w = World::new();
    assert_eq!(w.glance(), (14, vec![0, 1, 2, TOTAL]));
    assert_eq!(w.read(), (14, vec![]));
    saved_whole(w, Mill::saved);
}

/// The areas main holds in memory answer the fork too, in slots of its own.
#[test]
fn saving_on_a_fork_saves_the_children_there_and_leaves_its_parent_branch_whole() {
    let w = World::new();
    w.glance();
    let fork = w.maker.branches().create("fork").unwrap();
    w.maker.branches().switch(fork).unwrap();
    assert_eq!(w.read(), (14, vec![]));
    causes(&w.maker.pin().unwrap(), &w.ids);
    w.maker.branches().switch(MAIN).unwrap();
    assert_eq!(w.read(), (14, vec![]));
    causes(&w.maker.pin().unwrap(), &w.ids);
    let w = w.reopened::<Mill>();
    for branch in [fork, MAIN] {
        w.set(branch, 1, 7);
        w.maker.branches().switch(branch).unwrap();
        assert_eq!(w.read(), (1 + 49 + 9, vec![1, TOTAL]));
    }
}

/// Nothing is left to save for an area no longer in memory, and saving the
/// total without it would cut its causes short. That area alone runs again.
#[test]
fn a_child_that_left_memory_runs_again_to_be_saved_with_its_parent() {
    let w = World::with(config().memo_budget(MemoBudget::entries(4.try_into().unwrap())));
    assert_eq!(w.glance(), (14, vec![0, 1, 2, TOTAL]));
    // Area 0 was used longest ago.
    let pin = w.maker.pin().unwrap();
    pin.once::<Plain>(Plainly::Area(w.ids[2], 1)).unwrap();
    drop(pin);
    w.ran.take();
    assert_eq!(w.read(), (14, vec![0]));
    saved_whole(w, Mill::saved);
}

/// However few answers the budget has room for, a typed reading is saved with
/// all three areas.
#[test]
fn a_typed_reading_is_saved_whole_whatever_the_budget() {
    for (below_another, warmed) in [(false, true), (true, true), (true, false)] {
        for entries in 1..=9 {
            let budget = MemoBudget::entries(entries.try_into().unwrap());
            let w = World::with(config().memo_budget(budget));
            let pin = w.maker.pin().unwrap();
            let totals: Totals = match below_another {
                true => Mill::saved,
                false => appraised,
            };
            if warmed && below_another {
                w.glance();
            } else if warmed {
                let asked = Appraising {
                    blanks: w.ids.clone(),
                    declined: false,
                };
                pin.demand::<Appraise>(&asked).unwrap();
            }
            let total = if below_another {
                let total = Passing::On(Totalled::Areas(w.ids.clone()));
                taken(w.home.persist::<Passes>(&pin, &total).unwrap())
            } else {
                appraised(&w.home, &pin, &w.ids)
            };
            assert_eq!(total, 14);
            let why = pin.why_derived(w.ids[0], Blank::TOTAL, CAUSES).unwrap();
            assert!(why.is_some(), "{entries} entries, warmed: {warmed}");
            drop(pin);
            w.ran.take();
            saved_whole(w, totals);
        }
    }
}

/// The sum of the areas of all blanks, none of which publishes its answer.
fn unpublished<W>(w: &World) -> (i64, Vec<usize>)
where
    W: WorthRecipe<Question = Plainly, Output = i64, Refusal = NoRefusal>,
    Mill: Declares<Producer, W>,
{
    let sum = Plainly::Sum(w.ids.clone());
    let total = w.home.save::<W>(&w.maker.pin().unwrap(), sum);
    (total.unwrap(), w.ran.take())
}

/// Whether the parent branch's answers are still those computed there or were
/// read back from its slots, and whether or not the children are of the same
/// producer.
#[test]
fn saving_on_a_fork_saves_children_that_publish_nothing() {
    fn check<W>(reopened: bool)
    where
        W: WorthRecipe<Question = Plainly, Output = i64, Refusal = NoRefusal>,
        Mill: Declares<Producer, W>,
    {
        let mut w = World::new();
        assert_eq!(unpublished::<W>(&w), (14, vec![0, 1, 2, TOTAL]));
        if reopened {
            w = w.reopened();
            for &blank in &w.ids {
                let pin = w.maker.pin().unwrap();
                pin.once::<Plain>(Plainly::Area(blank, 0)).unwrap();
            }
            assert_eq!(unpublished::<W>(&w), (14, vec![]));
        }
        let fork = w.maker.branches().create("fork").unwrap();
        w.maker.branches().switch(fork).unwrap();
        let read = unpublished::<W>(&w);
        assert_eq!(read, (14, vec![]), "reopened: {reopened}");
        let w = w.reopened::<Mill>();
        w.set(fork, 1, 7);
        w.maker.branches().switch(fork).unwrap();
        let read = unpublished::<W>(&w);
        assert_eq!(read, (1 + 49 + 9, vec![1, TOTAL]), "reopened: {reopened}");
    }
    for reopened in [false, true] {
        check::<Apart>(reopened);
        check::<Plain>(reopened);
    }
}

/// A declined question is an answer like any other, so the total that
/// carried on without it is saved whole.
#[test]
fn a_total_answered_around_a_declined_question_is_saved_with_it() {
    let w = World::new();
    let around = || Totalled::Around(w.ids.clone());
    let pin = w.maker.pin().unwrap();
    assert_eq!(w.home.save::<Total>(&pin, around()).unwrap(), 5);
    assert_eq!(w.ran.take(), [1]);
    let why = pin.why_derived(w.ids[0], Blank::TOTAL, CAUSES).unwrap();
    assert!(why.is_some());
    drop(pin);
    let around = around();
    let w = w.reopened::<Mill>();
    let pin = w.maker.pin().unwrap();
    assert_eq!(w.home.save::<Total>(&pin, around).unwrap(), 5);
    assert_eq!(w.ran.take(), NONE);
}
