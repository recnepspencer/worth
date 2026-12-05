//! A view's keyed read depends on its one point, and its list on every member.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_host::facade::primary_graph::WorthQueryApplicationUncommitted as Uncommitted;
use worth_query_host::facade::WorthQuerySessionRunDenial as Run;

use super::reads::{race_next_stamp_on_this_thread, Sought, Stamp};
use super::{RunDenial, Sketches, Store};

/// Commits `competitor` on another thread after a stamp of sketch 1 decided
/// and before it commits, and returns how the stamp ended.
fn stamp_racing(
    sketches: &Arc<Sketches>,
    sought: Sought,
    competitor: impl FnOnce(&Sketches) + Send + 'static,
) -> Result<(), RunDenial> {
    // A stamp's own key, so it never borrows its rival's automatic one.
    static NEXT_KEY: AtomicU64 = AtomicU64::new(1 << 40);
    let request = NEXT_KEY.fetch_add(1, Ordering::Relaxed);
    let racing = Arc::clone(sketches);
    race_next_stamp_on_this_thread(move || {
        std::thread::scope(|threads| {
            threads
                .spawn(|| competitor(&racing))
                .join()
                .expect("the competitor commits");
        });
    });
    sketches
        .session()
        .run_with_key(Stamp { sketch: 1, sought }, &request)
        .map(drop)
}

fn key(key: &str) -> Sought {
    Sought::Key(key.to_owned())
}

fn assert_stale(ended: Result<(), RunDenial>) {
    assert!(
        matches!(&ended, Err(Run::Uncommitted(uncommitted)) if matches!(uncommitted.as_ref(), Uncommitted::Stale(_))),
        "{ended:?}"
    );
}

#[test]
fn a_present_key_ignores_siblings_and_goes_stale_when_its_child_is_renamed() {
    let sketches = Arc::new(Sketches::open(Store::Memory, "present-key"));
    sketches.draw(1, &["p1", "p2"]);

    stamp_racing(&sketches, key("p1"), |s| s.draw(1, &["p3"])).unwrap();
    stamp_racing(&sketches, key("p1"), |s| s.rename(1, "p2", "p4", 1)).unwrap();
    stamp_racing(&sketches, key("p1"), |s| s.solve(1, "p4", b"c").unwrap()).unwrap();

    assert_stale(stamp_racing(&sketches, key("p1"), |s| {
        s.rename(1, "p1", "p5", 1)
    }));
}

#[test]
fn an_absent_key_ignores_other_owners_and_goes_stale_when_a_child_takes_it() {
    let sketches = Arc::new(Sketches::open(Store::Memory, "absent-key"));
    sketches.draw(1, &["p1"]);

    stamp_racing(&sketches, key("p9"), |s| s.draw(1, &["p2"])).unwrap();
    stamp_racing(&sketches, key("p9"), |s| s.draw(2, &["p9"])).unwrap();

    assert_stale(stamp_racing(&sketches, key("p9"), |s| s.draw(1, &["p9"])));
    assert_stale(stamp_racing(&sketches, key("p8"), |s| {
        s.rename(1, "p1", "p8", 1)
    }));
}

#[test]
fn a_list_ignores_other_owners_and_goes_stale_when_its_members_or_keys_change() {
    let sketches = Arc::new(Sketches::open(Store::Memory, "list"));
    sketches.draw(1, &["p1"]);

    stamp_racing(&sketches, Sought::All, |s| s.draw(2, &["p1"])).unwrap();
    stamp_racing(&sketches, Sought::All, |s| s.rename(1, "p1", "p1", 4)).unwrap();

    assert_stale(stamp_racing(&sketches, Sought::All, |s| s.draw(1, &["p2"])));
    assert_stale(stamp_racing(&sketches, Sought::All, |s| {
        s.rename(1, "p1", "p3", 1)
    }));
}
