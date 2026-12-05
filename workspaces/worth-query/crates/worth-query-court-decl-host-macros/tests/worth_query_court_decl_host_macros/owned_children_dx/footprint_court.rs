//! A keyed lookup depends on its one point, present or absent.
use std::sync::Arc;

use worth_query_host::facade::primary_graph::WorthQueryApplicationUncommitted as Uncommitted;
use worth_query_host::facade::WorthQuerySessionRunDenial as Run;

use super::handler::race_next_edit_on_this_thread;
use super::program::RunDenial;
use super::schema::Verb;
use super::Desk;

/// Commits `competitor` on another thread after `lookup` decided and before
/// it commits, and returns how the lookup ended.
fn lookup_racing(desk: &Arc<Desk>, key: &str, competitor: (u64, Verb)) -> Result<(), RunDenial> {
    let racing = Arc::clone(desk);
    race_next_edit_on_this_thread(move || {
        std::thread::scope(|threads| {
            threads
                .spawn(|| racing.edit(competitor.0, competitor.1))
                .join()
                .expect("the competitor runs")
                .expect("the competitor commits");
        });
    });
    let key = key.to_owned();
    desk.edit(1, Verb::Lookup { key })
}

fn assert_stale(ended: Result<(), RunDenial>) {
    assert!(
        matches!(&ended, Err(Run::Uncommitted(uncommitted)) if matches!(uncommitted.as_ref(), Uncommitted::Stale(_))),
        "{ended:?}"
    );
}

fn add(key: &str) -> Verb {
    Verb::Add {
        keys: vec![key.to_owned()],
        marked: false,
    }
}

fn rename(from: &str, to: &str) -> Verb {
    Verb::Rename {
        from: from.to_owned(),
        to: to.to_owned(),
    }
}

fn annotate(key: &str) -> Verb {
    Verb::Annotate {
        key: key.to_owned(),
    }
}

#[test]
fn a_present_key_ignores_sibling_edits_and_goes_stale_when_it_moves() {
    let desk = Arc::new(Desk::new());
    desk.add(1, &["p1", "p2", "p3"]).unwrap();

    lookup_racing(&desk, "p1", (1, annotate("p2"))).unwrap();
    lookup_racing(&desk, "p1", (1, rename("p2", "p4"))).unwrap();
    lookup_racing(&desk, "p1", (1, add("p5"))).unwrap();
    // The point is the child holding the key, not the child's other fields.
    lookup_racing(&desk, "p1", (1, annotate("p1"))).unwrap();

    assert_stale(lookup_racing(&desk, "p1", (1, rename("p1", "p6"))));
    let moved = Verb::Move {
        key: "p3".to_owned(),
        sketch: 2,
    };
    assert_stale(lookup_racing(&desk, "p3", (1, moved)));
}

#[test]
fn an_absent_key_ignores_other_keys_and_goes_stale_when_a_child_takes_it() {
    let desk = Arc::new(Desk::new());
    desk.add(1, &["p1", "p2"]).unwrap();
    desk.add(2, &["p8"]).unwrap();

    lookup_racing(&desk, "p9", (1, add("p10"))).unwrap();
    lookup_racing(&desk, "p9", (1, rename("p10", "p11"))).unwrap();
    // The same key under another owner is another point.
    lookup_racing(&desk, "p9", (2, add("p9"))).unwrap();

    assert_stale(lookup_racing(&desk, "p9", (1, add("p9"))));
    assert_stale(lookup_racing(&desk, "p12", (1, rename("p2", "p12"))));
    let moved = Verb::Move {
        key: "p8".to_owned(),
        sketch: 1,
    };
    assert_stale(lookup_racing(&desk, "p8", (2, moved)));
}
