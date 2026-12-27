//! An answer is saved with everything its causes lead through, wherever the
//! home held it: beside a preview, in memory alone, or on another branch.

use worth_query_host::MemoBudget;

use super::landing::causes;
use super::*;

/// What a cold home knows of the total on `w`'s main: its causes are whole,
/// and an edit of blank 1 reruns that blank's area and the total alone.
fn saved_whole(w: World) {
    let (total, ran) = w.read();
    assert_eq!(ran, NONE, "it was saved once already");
    let expected = causes(&w.maker.pin().unwrap(), &w.ids);
    let pin = w.maker.pin().unwrap();
    let side = |at: usize| pin.view(w.ids[at]).unwrap().side;
    let others = side(0) * side(0) + side(2) * side(2);
    drop(pin);
    let (home, maker, ids) = w.reopened::<Mill>();
    let ran = Ran::default();
    let read = || {
        let total = ran.persisted::<_, Area>(&home, &maker.pin().unwrap(), &ids);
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
        pin.produce::<Area>(of_area(self.ids[at], &row), |r| {
            self.ran.area(r, (at, self.ids[at]))
        })
        .unwrap();
        assert_eq!(self.ran.take(), [at]);
    }

    /// The total as a plain pin of the head reads it, saving nothing.
    fn glance(&self) -> (i64, Vec<usize>) {
        let pin = self.maker.pin().unwrap();
        let total = pin.produce::<Total>(of_total(self.ids[0]), |r| {
            self.ran.total::<_, Area>(r, &self.ids)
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
    saved_whole(w);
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
        saved_whole(w);
    }
}

#[test]
fn saving_an_answer_computed_in_memory_saves_its_children() {
    let w = World::new();
    assert_eq!(w.glance(), (14, vec![0, 1, 2, TOTAL]));
    assert_eq!(w.read(), (14, vec![]));
    saved_whole(w);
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
    pin.produce::<Area>(Reading::for_rows(b"other", &row), |r| {
        w.ran.area(r, (2, w.ids[2]))
    })
    .unwrap();
    drop(pin);
    w.ran.take();
    assert_eq!(w.read(), (14, vec![0, TOTAL]));
    saved_whole(w);
}
