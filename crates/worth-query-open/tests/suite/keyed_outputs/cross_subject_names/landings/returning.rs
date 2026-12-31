//! Main may have retired a name the draft still holds. It returns under the
//! draft's lineage, on the parcel main last gave it.
use super::*;

const DIVERGENT: &str = "divergent emitted lineage";

/// Main dropped one half. The draft kept it, or absorbed another into it.
#[test]
fn a_half_main_dropped_lands_wherever_the_draft_still_has_it() {
    let start = ["w=first", "l=l", "", ""];
    let split: Plans<'_> = &[(0, "r<w#1 half<w#2")];
    for (drafted, ends) in [
        (
            &[(0, "half<w#2"), (1, ""), (2, "m<<r+l")][..],
            ["2/m", "2/m"],
        ),
        (&[(0, "half<w#2"), (1, ""), (2, "l<<l+r")], ["2/l", "2/l"]),
    ] {
        let check = |w: &World, r: EntityName, l: EntityName| {
            assert_eq!([w.now(r), w.now(l)], ends.map(|end| [end]));
        };
        let w = setup(&RamDisk::new(), &start);
        w.plan(split).unwrap();
        let [r, l] = [w.name(0, "r"), w.name(1, "l")];
        let gesture = w.s.begin_gesture().unwrap();
        w.redraft(&gesture, &[], drafted).unwrap();
        w.plan(&[(0, "half<w#2")]).unwrap();
        gesture.adopt(None).unwrap();
        check(&w, r, l);

        let w = setup(&RamDisk::new(), &start);
        w.plan(split).unwrap();
        let [r, l] = [w.name(0, "r"), w.name(1, "l")];
        let draft = w.fork();
        w.plan(drafted).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.plan(&[(0, "half<w#2")]).unwrap();
        w.land(draft);
        check(&w, r, l);
    }
}

/// Both branches split the parcel alike. Main drops a half again, which the
/// draft keeps under its plan or a silent one.
#[test]
fn a_half_both_branches_made_returns_after_main_dropped_it() {
    let split: Plans<'_> = &[(0, "half<w#2"), (1, "r<w#1")];
    let main: &[Plans<'_>] = &[split, &[(1, "")]];
    for next in [None, Some("r"), Some("r<w#1 p=p"), Some("r p=p")] {
        let next = next.map(|plan| [(1, plan)]);
        let mut drafted = vec![split];
        drafted.extend(next.iter().map(|plans| &plans[..]));
        beside(&["w=first", ""], &drafted, main, |w, names, landed| {
            assert_eq!(landed, Ok(()), "{next:?}");
            assert_eq!(w.names(), *names.last().unwrap());
            assert_eq!(w.now(names[0]["0/w"]), ["0/half", "1/r"]);
            // The plan is settled, so it may stay beside anything new.
            w.plan(&[(1, "r<w#1 q=q")]).unwrap();
            assert_eq!(w.now(names[1]["1/r"]), ["1/r"]);
        });
    }
}

/// The same for a parcel both branches merged under a new name.
#[test]
fn a_merged_parcel_both_branches_made_returns_after_main_dropped_it() {
    let merge: Plans<'_> = &[(0, ""), (1, "m<v+u")];
    let main: &[Plans<'_>] = &[merge, &[(1, "")]];
    for next in [None, Some("m"), Some("m<v+u p=p")] {
        let next = next.map(|plan| [(1, plan)]);
        let mut drafted = vec![merge];
        drafted.extend(next.iter().map(|plans| &plans[..]));
        beside(&["v=v u=u", ""], &drafted, main, |w, names, landed| {
            assert_eq!(landed, Ok(()), "{next:?}");
            assert_eq!(w.names(), *names.last().unwrap());
            for key in ["0/v", "0/u"] {
                assert_eq!(w.now(names[0][key]), ["1/m"]);
            }
            w.plan(&[(1, "m<v+u q=q")]).unwrap();
        });
    }
}

/// Main split the half again, so it no longer has one place to return to.
#[test]
fn a_half_main_split_again_never_returns() {
    let split: Plans<'_> = &[(0, "half<w#2"), (1, "r<w#1 l=l")];
    let start = ["w=first", "", ""];
    for drafted in [
        &[split, &[(1, "m<<r+l")]][..],
        &[split, &[(1, "r<<r+l")]],
        &[split, &[(1, "r<<r+l")], &[(1, "r")]],
        &[split, &[(1, "r l=l")]],
    ] {
        let main: &[Plans<'_>] = &[split, &[(1, ""), (2, "x<r#1 y<r#2")]];
        beside(&start, drafted, main, |_, _, landed| {
            assert_eq!(landed, Err(DIVERGENT), "{drafted:?}");
        });
    }
}

/// Main's parcel of the same birth came and went under another key, and the
/// draft's row stands for it once it lands.
#[test]
fn a_birth_main_had_and_dropped_returns_on_mains_parcel() {
    for (from, to) in [(0, 1), (1, 0), (0, 0)] {
        let main: &[Plans<'_>] = &[&[(from, "x=b")], &[(from, "")]];
        for next in [None, Some("b"), Some("b p=p"), Some("b<<b+q")] {
            let first = [(to, ["b=b", "b=b q=q"][usize::from(next == Some("b<<b+q"))])];
            let next = next.map(|plan| [(to, plan)]);
            let mut drafted = vec![&first[..]];
            drafted.extend(next.iter().map(|plans| &plans[..]));
            beside(&["", ""], &drafted, main, |w, names, landed| {
                assert_eq!(landed, Ok(()), "{next:?}");
                let last = names.last().unwrap();
                assert_eq!(w.names(), *last);
                for name in names[1].values() {
                    assert_eq!(w.now(*name), [format!("{to}/b")]);
                }
            });
        }
    }
}

/// The draft adds a crate. Main renames the suppressed side and may
/// also arrange a handoff that defers settlement of the whole shelf.
#[test]
fn a_split_restored_under_a_new_slot_lands_once() {
    compare_split_landing(false);
}

#[test]
fn a_cherry_picked_split_lands_once_across_settlement_waves() {
    compare_split_landing(true);
}

fn compare_split_landing(pick: bool) {
    // In the second case y needs the departing name at z. The whole
    // shelf waits another settlement after the draft has named a.
    for (start, split, suppressed, renamed) in [
        ("w=first", "a<w#1 b<w#2", "^c<w#1", "^a<w#1"),
        (
            "w=first z=zed",
            "a<w#1 b<w#2 z=zed",
            "^c<w#1 z=zed",
            "^a<w#1 ~z=zed ^y=zed",
        ),
    ] {
        // Fresh holders (y) depend on the branch and clock. Repeat
        // the same history on main in two independent worlds.
        let replay = |land: bool| {
            let w = setup(&RamDisk::new(), &[start]);
            w.plan(&[(0, split)]).unwrap();
            let original = (w.name(0, "a"), w.parcel(0, "a"));
            w.plan(&[(0, suppressed)]).unwrap();
            let remaining = w.names();
            assert!(w.now(original.0).is_empty());

            let draft = w.fork();
            waves::crated(&w, &[]).unwrap();
            let selected = w.s.pin().unwrap().commit();
            assert_eq!((w.name(0, "c"), w.parcel(0, "c")), original);

            w.s.branches().switch(MAIN).unwrap();
            w.plan(&[(0, renamed)]).unwrap();
            assert_eq!(w.names(), remaining);
            if !land {
                waves::crated(&w, &[]).unwrap();
            } else if pick {
                w.s.branches().cherry_pick(selected).unwrap();
            } else {
                w.land(draft);
            }
            assert_eq!((w.name(0, "a"), w.parcel(0, "a")), original);
            let result = (w.names(), parcels(&w.s));
            w.plan(&[(0, "")]).unwrap();
            assert!(w.now(original.0).is_empty());
            w.plan(&[(0, "a<w#1")]).unwrap();
            assert_eq!((w.name(0, "a"), w.parcel(0, "a")), original);
            result
        };
        assert_eq!(replay(true), replay(false));
    }
}
