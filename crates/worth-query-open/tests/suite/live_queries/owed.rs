//! A paced page owes its reader a change until it delivers it. Its pace hears
//! the change once however often it is polled, a refused evaluation waits out
//! its backoff, and an ordinary and a settled page refused at any step of a
//! poll each deliver the change once.

use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::{OpsLiveExt, OpsSessionExt};

use worth_query_decl::{EntityRef, IndexProbe};
use worth_query_host::{Acted, Error, Frame, Home, Pace, Run, Session, Tick};
use worth_query_open::{HomeConfig, RamDisk, RamMedia};

use super::super::fixture::{config_at, open_on, principal, Cad, RefusedReads, Seen, EDITOR};
use super::super::lean_vectors::{definition, numbers};
use super::super::witnessed_rows::paths::{
    area, open_with, Assembly, Container, Edit as Assemble, ProjectedAreas, Root, Step,
};
use super::{clocked, insert, live, span};

const MODEL: &str = include_str!("../../../../../proofs/lean/live_footprint/LiveFootprint.lean");

#[test]
fn a_held_change_is_heard_once_however_often_its_page_is_polled() {
    for pace in [
        Pace::debounce(span(1_000)),
        Pace::throttle(span(1_000), false),
    ] {
        let (clock, _home, editor) = clocked();
        let mut page = live(&editor, pace);
        assert_eq!(page.poll(), Seen::Rows(0));
        clock.advance(Duration::from_millis(5)).unwrap();
        assert_eq!(page.poll(), Seen::Quiet);
        let before = page.stats().evaluations;
        insert(&editor, "held", 1);
        assert_eq!(page.poll(), Seen::Pending);
        let due = page.next_wake().unwrap();
        for _ in 0..50 {
            clock.advance(Duration::from_micros(10)).unwrap();
            assert_eq!(page.poll(), Seen::Pending, "{pace:?}");
            assert_eq!(page.next_wake(), Some(due), "{pace:?}: the window moved");
        }
        assert_eq!(page.stats().evaluations, before);
        clock.advance(Duration::from_micros(500)).unwrap();
        assert_eq!(page.poll(), Seen::Rows(1), "{pace:?}");
        assert_eq!(page.stats().evaluations, before + 1);
        assert_eq!(page.poll(), Seen::Quiet, "{pace:?}");
    }
}

/// A live page as these tests drive it: one poll, its next wake, and how
/// often it evaluated, where it counts that.
type Polled = (Result<Seen, Error>, Option<Tick>, u64);

/// Where a poll owing a change was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Refused {
    /// Before it evaluated: the next poll may try at once.
    Following,
    /// In its evaluation, which waits out a backoff.
    Evaluating,
    /// Nowhere: the poll delivered the change itself.
    Nowhere,
}

const BACKOFF: Duration = Duration::from_millis(1);

/// Polls a page owing a change with the poll's `nth` wall reading refused,
/// and holds it to delivering the change once: `None` when the poll read
/// the clock less often.
fn repays(clock: &RefusedReads, nth: u64, mut poll: impl FnMut() -> Polled) -> Option<Refused> {
    let ((first, wake, evaluated), reached) = clock.refusing(nth, &mut poll);
    let refused = match (first, wake) {
        (Ok(Seen::Rows(_)), _) => Refused::Nowhere,
        (Err(_), None) => {
            assert!(matches!(poll().0.unwrap(), Seen::Rows(_)), "step {nth}");
            Refused::Following
        }
        (Ok(Seen::Pending) | Err(_), Some(until)) => {
            for _ in 0..20 {
                let (held, wake, evaluations) = poll();
                assert_eq!(
                    held.unwrap(),
                    Seen::Pending,
                    "step {nth}: backoff cut short"
                );
                assert_eq!((wake, evaluations), (Some(until), evaluated), "step {nth}");
            }
            clock.advance(BACKOFF);
            assert!(matches!(poll().0.unwrap(), Seen::Rows(_)), "step {nth}");
            Refused::Evaluating
        }
        (other, wake) => panic!("step {nth} lost the change: {other:?}, {wake:?}"),
    };
    // Twice: a debt left standing would reset the page only a poll later.
    for _ in 0..2 {
        assert_eq!(poll().0.unwrap(), Seen::Quiet, "step {nth}: told twice");
    }
    reached.then_some(refused)
}

/// Every step at which `run` can be refused, in order.
fn swept(run: impl Fn(u64) -> Option<Refused>) -> Vec<Refused> {
    let steps: Vec<_> = (1..=64).map_while(run).collect();
    assert!(
        steps.len() < 64,
        "a poll reads the clock a bounded number of times"
    );
    for refused in [Refused::Following, Refused::Evaluating] {
        assert!(steps.contains(&refused), "never {refused:?}: {steps:?}");
    }
    steps
}

fn editor_at(clock: &Arc<RefusedReads>) -> (Home<Cad>, Session<Cad>) {
    let home = open_on(RamMedia::new(&RamDisk::new()), config_at(clock.clone()));
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor)
}

#[test]
fn a_page_refused_at_any_step_delivers_the_change_once() {
    for switches in [false, true] {
        let steps = swept(|nth| {
            let clock = RefusedReads::new();
            let (home, editor) = editor_at(&clock);
            let feature = editor.branches().create("feature").unwrap();
            let elsewhere = home.session(editor.principal()).unwrap();
            elsewhere.branches().switch(feature).unwrap();
            insert(&elsewhere, "feature only", 1);
            let mut page = live(&editor, Pace::immediate());
            assert_eq!(page.poll(), Seen::Rows(0));
            if switches {
                editor.branches().switch(feature).unwrap();
            } else {
                insert(&editor, "owed", 1);
            }
            repays(&clock, nth, || {
                (page.try_poll(), page.next_wake(), page.stats().evaluations)
            })
        });
        if switches {
            // Only the step entering the branch, past the switch, is
            // refused between two drains.
            let gap = [Refused::Nowhere, Refused::Following, Refused::Nowhere];
            assert!(steps.windows(3).any(|w| w == gap), "{steps:?}");
        }
    }
}

/// An assembly whose one step stands at 1, with its author.
fn assembly(
    config: HomeConfig,
) -> (
    Home<Assembly>,
    Session<Assembly>,
    EntityRef<Root>,
    EntityRef<Step>,
) {
    let home = open_with(&RamDisk::new(), config, Arc::default());
    let author = home.session(principal(&home, "author", EDITOR)).unwrap();
    let (root, step) = author
        .act(Run::fresh(author.principal(), Assemble {}), |w, _| {
            let container = w.insert(Container { size: 1 })?;
            let root = w.insert(Root { container })?;
            let step = Step {
                container,
                offset: 1,
                cost: 0,
            };
            Ok((root, w.insert(step)?))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    (home, author, root, step)
}

#[test]
fn a_settled_page_refused_at_any_step_delivers_the_change_once() {
    let place = |author: &Session<Assembly>, step| {
        author
            .act(Run::fresh(author.principal(), Assemble {}), |w, _| {
                w.set(step, Step::OFFSET, 5)
            })
            .and_then(Acted::executed)
            .unwrap();
    };
    for switches in [false, true] {
        swept(|nth| {
            let clock = RefusedReads::new();
            let (home, author, root, step) = assembly(config_at(clock.clone()));
            let feature = author.branches().create("feature").unwrap();
            let elsewhere = home.session(author.principal()).unwrap();
            elsewhere.branches().switch(feature).unwrap();
            place(&elsewhere, step);
            let probe = IndexProbe::overlapping_in(root, area(5)).unwrap();
            let mut page = author
                .live_settled::<ProjectedAreas>(probe, Pace::immediate())
                .unwrap();
            assert!(matches!(page.poll().unwrap(), Frame::Reset(_)));
            if switches {
                author.branches().switch(feature).unwrap();
            } else {
                place(&author, step);
            }
            repays(&clock, nth, || {
                let seen = page.poll().map(|frame| match frame {
                    Frame::Reset(page) => Seen::Rows(page.into_parts().0.len()),
                    Frame::Delta(delta) => Seen::Rows(delta.changed.len()),
                    Frame::Pending { .. } => Seen::Pending,
                    Frame::Quiet => Seen::Quiet,
                });
                (seen, page.next_wake(), 0)
            })
        });
    }
}

/// The wall reading of a page's poll that enters its evaluation.
const EVALUATING: u64 = 3;

#[test]
fn a_debounced_page_waits_and_delivers_as_the_delivery_model_proves() {
    let list = |name: &str| numbers(definition(MODEL, name));
    let clock = RefusedReads::new();
    let (_home, editor) = editor_at(&clock);
    let mut page = live(&editor, Pace::debounce(span(list("window")[0])));
    assert_eq!(page.poll(), Seen::Rows(0));
    clock.advance(Duration::from_secs(1));
    assert_eq!(page.poll(), Seen::Quiet);
    let mut now = 1_000_000;
    let (mut landed, mut told) = (0, Vec::new());
    for step in list("pageScript").chunks(3) {
        clock.advance(Duration::from_micros(step[0]));
        now += step[0];
        for _ in 0..step[1] {
            landed += 1;
            insert(&editor, &format!("landed{landed:02}"), 1);
        }
        let seen = match step[2] {
            0 => page.poll(),
            _ => {
                let (seen, reached) = clock.refusing(EVALUATING, || page.poll());
                assert!(reached, "{step:?} evaluates");
                seen
            }
        };
        told.push(match seen {
            Seen::Quiet => 0,
            Seen::Rows(_) => 1,
            Seen::Pending => 3,
        });
        told.push(page.next_wake().map_or(0, |due| due.get() - now));
    }
    assert_eq!(told, list("heldVector"));
}
