//! A kept merge settles once. The same plan stated again joins nothing more,
//! and any other plan is a merge of its own, judged by what leaves with it.
use super::super::refusals::MISSING;
use super::*;

const FRESH: &str = "merge needs a fresh holder";
const STANDS: &str = "a merged row is still in the set";

/// Runs `steps` on every path, then asserts each plan is refused and leaves
/// the names as they were.
fn refuses(start: &[&str], steps: Steps<'_>, refused: &[(Plans<'_>, &str)]) {
    everywhere(start, steps, |w, _| {
        let held = w.names();
        for (plans, reason) in refused {
            w.refuse(plans, reason);
        }
        assert_eq!(w.names(), held);
    });
}

#[test]
fn a_changed_plan_cannot_absorb_a_parcel_that_stands_or_never_was() {
    for (kept, again) in [("right", "right<<right"), ("m", "m<<right")] {
        let settled = format!("{kept}<<right+l");
        let steps: Steps<'_> = &[(&[], &[(0, &settled)])];
        let reason = [FRESH, MISSING][usize::from(kept == "right")];
        for more in ["l+k", "k", "nonexistent", "l+nonexistent"] {
            let plan = format!("{again}+{more}");
            let refused: &[(Plans<'_>, &str)] = &[
                (&[(0, &plan)], reason),
                // Stating the sibling's set again changes nothing.
                (&[(0, &plan), (1, "k=k p=p")], reason),
            ];
            refuses(&["right=r l=l", "k=k"], steps, refused);
        }
    }
}

/// What the changed plan adds does leave. The old one had its parcel.
#[test]
fn a_changed_plan_states_only_what_its_own_commit_absorbs() {
    let steps: Steps<'_> = &[
        (&[], &[(0, "right<<right+l")]),
        (&[], &[(0, "right<<right+k"), (1, "")]),
    ];
    everywhere(&["right=r l=l", "k=k"], steps, |w, names| {
        for key in ["0/right", "0/l", "1/k"] {
            assert_eq!(w.now(names[0][key]), ["0/right"]);
        }
    });
    let both = [(0, "right<<right+l+k"), (1, "")];
    refuses(&["right=r l=l", "k=k"], &steps[..1], &[(&both, MISSING)]);
}

#[test]
fn a_changed_plan_never_takes_over_a_slot_another_merge_settled() {
    let settled: Steps<'_> = &[(&[], &[(0, "x<<x+y")])];
    let refused: &[(Plans<'_>, &str)] = &[
        (&[(0, "x<<right+l")], FRESH),
        (&[(0, "x<<right+l"), (1, "right=r l=l p=p")], FRESH),
        (&[(0, "x<<right+l"), (1, "")], FRESH),
        (&[(0, "x<<right+l right=new")], STANDS),
    ];
    refuses(&["x=x y=y", "right=r l=l"], settled, refused);
}

/// Another shelf's parcel comes and goes under a key the merge absorbed, or
/// under the one whose name it moved.
#[test]
fn a_settled_plan_ignores_a_siblings_parcel_under_a_key_it_absorbed() {
    for (settled, kept) in [("right<<right+l", "0/right"), ("m<<right+l", "0/m")] {
        for other in ["l=other", "right=other", "l=other right=more"] {
            let more = format!("{settled} p=p");
            let merge: Plans<'_> = &[(0, settled)];
            let born: Plans<'_> = &[(1, other)];
            let alone: Plans<'_> = &[(1, "")];
            let together: Plans<'_> = &[(0, &more), (1, "")];
            let check = |w: &World, names: &[Names]| {
                for key in ["0/right", "0/l"] {
                    assert_eq!(w.now(names[0][key]), [kept], "{settled} {other}");
                }
                let before = names[names.len() - 2].iter();
                for (_, &name) in before.filter(|(at, _)| at.starts_with("1/")) {
                    // A landing never learns of a name only its draft held.
                    let left = resolved(&w.s, name).unwrap_or_default();
                    assert!(left.is_empty(), "{settled} {other}");
                }
            };
            for last in [alone, together] {
                let start = ["right=r l=l", ""];
                let steps = [merge, born, last].map(|plans| (&[][..], plans));
                everywhere(&start, &steps, check);
                everywhere(
                    &start,
                    &[steps[0], steps[1], (&[1], &last[..last.len() - 1])],
                    check,
                );
            }
        }
    }
}

#[test]
fn a_siblings_equal_key_that_stood_before_the_merge_leaves_it_alone_too() {
    for last in [&[(1, "")][..], &[(0, "right<<right+l p=p"), (1, "")]] {
        let steps: Steps<'_> = &[(&[], &[(0, "right<<right+l")]), (&[], last)];
        everywhere(&["right=r l=l", "l=other"], steps, |w, names| {
            assert_eq!(w.now(names[0]["0/right"]), ["0/right"]);
            assert_eq!(w.now(names[0]["0/l"]), ["0/right"]);
            assert!(w.now(names[0]["1/l"]).is_empty());
        });
    }
}

/// The draft only adds to a merge that main had settled before it.
#[test]
fn a_draft_over_a_settled_merge_absorbs_nothing_that_leaves_in_it() {
    for settled in ["right<<right+l", "m<<right+l"] {
        let more = format!("{settled} p=p");
        let both: Plans<'_> = &[(0, &more), (1, "")];
        for drafted in [
            &[both][..],
            &[&both[..1], &both[1..]],
            &[&both[1..], &both[..1]],
        ] {
            for merged in [false, true] {
                let w = setup(&RamDisk::new(), &["right=r l=l", "l=other"]);
                let [right, l, other] =
                    [(0, "right"), (0, "l"), (1, "l")].map(|(s, k)| w.name(s, k));
                w.plan(&[(0, settled)]).unwrap();
                if merged {
                    let draft = w.fork();
                    drafted.iter().for_each(|step| drop(w.plan(step).unwrap()));
                    w.s.branches().switch(MAIN).unwrap();
                    w.diverge();
                    w.land(draft);
                } else {
                    let gesture = w.s.begin_gesture().unwrap();
                    for step in drafted {
                        w.redraft(&gesture, &[], step).unwrap();
                    }
                    gesture.adopt(None).unwrap();
                }
                let kept = [format!("0/{}", settled.split_once('<').unwrap().0)];
                assert_eq!([w.now(right), w.now(l)], [kept.clone(), kept]);
                assert!(w.now(other).is_empty());
            }
        }
    }
}

/// A plan that went away and comes back is a new merge, which may absorb the
/// parcel that now leaves under the old key.
#[test]
fn a_plan_stated_again_after_it_was_dropped_is_a_new_merge() {
    for between in ["right=r", "right"] {
        let settle: Plans<'_> = &[(0, "right<<right+l")];
        let drop: Plans<'_> = &[(0, between)];
        let again: Plans<'_> = &[(0, "right<<right+l"), (1, "")];
        let steps = [settle, drop, again].map(|plans| (&[][..], plans));
        let start = ["right=r l=l", "l=other"];
        refuses(&start, &steps[..2], &[(settle, MISSING)]);
        everywhere(&start, &steps, |w, names| {
            for key in ["0/right", "0/l", "1/l"] {
                assert_eq!(w.now(names[0][key]), ["0/right"], "{between}");
            }
        });
    }
}

/// What a slot settled is history too: it goes and returns with its commit.
#[test]
fn a_settled_plan_is_undone_reverted_and_recovered_with_its_names() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["right=r l=l", "l=other"]);
    let [right, l] = [w.name(0, "right"), w.name(0, "l")];
    let kept = |w: &World| [right, l].map(|name| w.now(name)) == [["0/right"], ["0/right"]];
    w.plan(&[(0, "right<<right+l")]).unwrap();
    w.s.history().undo(&w.s.branch_head().unwrap()).unwrap();
    assert!(!kept(&w));
    w.s.history().redo(&w.s.branch_head().unwrap()).unwrap();
    w.refuse(&[(0, "right<<right+l+gone")], MISSING);

    let silent = w.plan(&[(0, "right")]).unwrap();
    w.refuse(&[(0, "right<<right+l")], MISSING);
    w.s.branches()
        .revert_commit(silent.unwrap().commit().unwrap())
        .unwrap();
    assert!(kept(&w));

    let who = w.s.principal();
    let World {
        home,
        s,
        shelves,
        warehouse,
        ..
    } = w;
    drop((s, home));
    disk.crash();
    let (home, runs) = open_storage(&disk);
    let s = home.session(who).unwrap();
    let w = World {
        home,
        s,
        warehouse,
        shelves,
        runs,
    };
    let other = w.name(1, "l");
    w.plan(&[(0, "right<<right+l p=p"), (1, "")]).unwrap();
    assert!(kept(&w));
    assert!(w.now(other).is_empty());
}

#[test]
fn a_drafted_keeper_can_absorb_a_siblings_key_while_its_own_stands() {
    let steps: Steps<'_> = &[(&[], &[(0, "right<<right+l l=local"), (1, "")])];
    everywhere(&["right=r l=local", "l=other"], steps, |w, names| {
        assert_eq!(w.now(names[0]["1/l"]), ["0/right"]);
        assert_eq!(w.now(names[0]["0/l"]), ["0/l"]);
        assert_eq!(names[1]["0/l"], names[0]["0/l"]);
    });
}
