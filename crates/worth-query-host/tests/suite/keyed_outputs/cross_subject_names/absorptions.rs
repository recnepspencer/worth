//! A merge may keep the name of one parcel. That parcel stays in its slot or
//! moves to a new one, and the names it absorbs lead to it from then on.
use super::landings::{beside, landings, Names, Plans};
use super::*;
use worth_query_host::SnapshotRead;

mod divergence;
mod dropped_keepers;
mod histories;
mod refusals;
mod settled_plans;

type Steps<'a> = &'a [(&'a [usize], Plans<'a>)];

/// Runs `steps` as commits of one branch, then as a draft that lands from an
/// adopted gesture and from a merged branch.
fn everywhere(plans: &[&str], steps: Steps<'_>, check: impl Fn(&World, &[Names])) {
    let w = setup(&RamDisk::new(), plans);
    let mut names = vec![w.names()];
    for (gone, plans) in steps {
        w.change(gone, plans).unwrap();
        names.push(w.names());
    }
    check(&w, &names);
    landings(plans, steps, check);
}

/// Where the parcel that keeps its name ends up.
const KEPT: [(usize, &str); 3] = [(0, "right"), (0, "m"), (2, "m")];

/// The plans that absorb `l` from shelf `from` into the parcel at `kept`.
/// The absorbed parcel's shelf is deleted, or left empty.
fn absorbing(kept: (usize, &str), from: usize, deleted: bool) -> (Vec<usize>, [String; 3]) {
    let mut plans = [const { String::new() }; 3];
    plans[kept.0] = format!("{}<<right+l", kept.1);
    (deleted.then_some(from).into_iter().collect(), plans)
}

fn borrowed<'a>(plans: &'a [String; 3], gone: &[usize]) -> Vec<(usize, &'a str)> {
    let plans = plans.iter().map(String::as_str).enumerate();
    plans.filter(|(shelf, _)| !gone.contains(shelf)).collect()
}

/// Each place the kept parcel can end up, with each way the other can leave.
fn each_way(check: impl Fn((usize, &str), usize, &[usize], Plans<'_>)) {
    for kept in KEPT {
        for (from, deleted) in [(0, false), (1, false), (1, true)] {
            let (gone, plans) = absorbing(kept, from, deleted);
            check(kept, from, &gone, &borrowed(&plans, &gone));
        }
    }
}

#[test]
fn a_kept_name_absorbs_a_parcel_however_it_leaves_its_shelf() {
    each_way(|(shelf, key), from, gone, plans| {
        let start = [["right=r l=l", "right=r"][from], ["", "l=l"][from], ""];
        let end = format!("{shelf}/{key}");
        everywhere(&start, &[(gone, plans)], |w, names| {
            let (first, last) = (&names[0], &names[1]);
            assert_eq!(last.len(), 1);
            assert_eq!(last[&end], first["0/right"]);
            assert_eq!(w.now(first["0/right"]), [&*end]);
            assert_eq!(w.now(first[&format!("{from}/l")]), [&*end]);
        });
    });
}

/// The draft splits a parcel, splits a half, and absorbs one quarter. The
/// other follows in a commit of its own.
#[test]
fn a_kept_name_absorbs_both_quarters_of_the_other_half_one_by_one() {
    each_way(|(shelf, key), from, gone, plans| {
        let apart = [
            (0, ["right<w#1 l<half#1 rest<half#2", "right<w#1"][from]),
            (1, ["", "l<half#1 rest<half#2"][from]),
        ];
        let rest = ["right<<right+rest l<half#1", "right<<right+rest"][from];
        let rest = [(0, rest), (1, ["", "l<half#1"][from])];
        let steps: Steps<'_> = &[
            (&[], &[(0, "right<w#1 half<w#2")]),
            (&[], &apart),
            (&[], &rest),
            (gone, plans),
        ];
        let end = format!("{shelf}/{key}");
        everywhere(&["w=first", "", ""], steps, |w, names| {
            let right = names[1]["0/right"];
            let quarters = ["rest", "l"].map(|key| names[2][&format!("{from}/{key}")]);
            assert_eq!(names[3]["0/right"], right);
            assert_eq!(names[4], Names::from([(end.clone(), right)]));
            for name in [names[0]["0/w"], names[1]["0/half"], right] {
                assert_eq!(w.now(name), [&*end]);
            }
            assert_eq!(quarters.map(|name| w.now(name)), [[&*end], [&*end]]);
        });
    });
}

#[test]
fn one_merge_absorbs_several_parcels_from_several_shelves() {
    for (shelf, key) in KEPT {
        let (gone, mut plans) = absorbing((shelf, key), 1, true);
        plans[shelf].push_str("+k+j");
        let start = ["right=r k=k", "l=l", "j=j"];
        let steps: Steps<'_> = &[(&gone, &borrowed(&plans, &gone))];
        everywhere(&start, steps, |w, names| {
            let end = format!("{shelf}/{key}");
            assert_eq!(names[1], Names::from([(end.clone(), names[0]["0/right"])]));
            for name in names[0].values() {
                assert_eq!(w.now(*name), [&*end]);
            }
        });
    }
}

#[test]
fn absorbing_one_quarter_leaves_the_other_in_place() {
    for (kept, plan) in [("right", "right<<right+lr"), ("m", "m<<right+lr")] {
        let plan = format!("{plan} ll<l#1");
        let steps: Steps<'_> = &[
            (&[], &[(0, "w=first")]),
            (&[], &[(0, "l<w#1 right<w#2")]),
            (&[], &[(0, "right<w#2 ll<l#1 lr<l#2")]),
            (&[], &[(0, &plan)]),
        ];
        everywhere(&[""], steps, |w, names| {
            let kept = format!("0/{kept}");
            assert_eq!(names[4][&kept], names[2]["0/right"]);
            assert_eq!(names[4]["0/ll"], names[3]["0/ll"]);
            for whole in [names[1]["0/w"], names[2]["0/l"]] {
                assert_eq!(w.now(whole), ["0/ll", &*kept]);
            }
            assert_eq!(w.now(names[3]["0/lr"]), [&*kept]);
            assert_eq!(w.now(names[3]["0/ll"]), ["0/ll"]);
        });
    }
}

/// What the kept parcel absorbed follows it through whatever comes next.
#[test]
fn an_absorbed_name_follows_the_kept_parcel_through_later_changes() {
    let settled = "right<<right+l p=p q=q";
    let cases: [(&[&str], &[&str]); 6] = [
        (&["a<right#1 b<right#2"], &["0/a", "0/b"]),
        (&["both<right+p"], &["0/both"]),
        (&["m<<right+p"], &["0/m"]),
        (&["m<<right+p q=q", "n<<m+q"], &["0/n"]),
        (&["p<<p+right"], &["0/p"]),
        (&[""], &[]),
    ];
    for (next, ends) in cases {
        let plans = std::iter::once(&settled).chain(next);
        let plans: Vec<_> = plans.map(|plan| [(0, *plan)]).collect();
        let steps: Vec<_> = plans.iter().map(|plan| (&[][..], &plan[..])).collect();
        everywhere(&["right=r l=l p=p q=q"], &steps, |w, names| {
            for key in ["0/right", "0/l"] {
                assert_eq!(w.now(names[0][key]), ends, "{next:?}");
            }
        });
    }
    let w = setup(&RamDisk::new(), &["right=r l=l"]);
    let names = ["right", "l"].map(|key| w.name(0, key));
    for plan in ["right<<right+l", "right!"] {
        w.plan(&[(0, plan)]).unwrap();
    }
    assert!(names.iter().all(|&name| w.now(name).is_empty()));
}

/// Once a merge has settled its plan may stay, return to the birth, or say
/// nothing, and the shelf may run again for another reason.
#[test]
fn a_settled_merge_keeps_its_names_whatever_its_plan_says_next() {
    for next in ["right<<right+l", "right=r", "right"] {
        let (again, more) = (format!("{next} p=p"), format!("{next} p=p q=q"));
        let steps: Steps<'_> = &[
            (&[], &[(0, "right<<right+l"), (1, "")]),
            (&[], &[(0, &again)]),
            (&[], &[(0, &more)]),
        ];
        everywhere(&["right=r", "l=l"], steps, |w, names| {
            assert_eq!(names[3]["0/right"], names[0]["0/right"]);
            assert_eq!(w.now(names[0]["1/l"]), ["0/right"], "{next}");
        });
    }
    for next in ["m<<right+l", "m"] {
        let again = format!("{next} p=p");
        let steps: Steps<'_> = &[(&[], &[(0, "m<<right+l"), (1, "")]), (&[], &[(0, &again)])];
        everywhere(&["right=r", "l=l"], steps, |w, names| {
            assert_eq!(names[2]["0/m"], names[0]["0/right"]);
            assert_eq!(w.now(names[0]["1/l"]), ["0/m"], "{next}");
        });
    }
}

/// The parcel itself stays, and so does what others know of it.
#[test]
fn a_parcel_that_absorbs_in_place_stays_the_same_parcel() {
    let steps = ["right<<right+l p=p", "right<<right+p"];
    let w = setup(&RamDisk::new(), &["right=r l=l p=p"]);
    let (right, name) = (w.parcel(0, "right"), w.name(0, "right"));
    for plan in steps {
        w.plan(&[(0, plan)]).unwrap();
        assert_eq!(w.parcel(0, "right"), right);
        let now = w.s.pin().unwrap();
        let lineage = now.lineage_of(right).unwrap().unwrap();
        assert!(lineage.parents.is_empty());
        assert_eq!(w.name(0, "right"), name);
    }
    for merged in [false, true] {
        let w = setup(&RamDisk::new(), &["right=r l=l p=p"]);
        let right = w.parcel(0, "right");
        if merged {
            let draft = w.fork();
            for plan in steps {
                w.plan(&[(0, plan)]).unwrap();
            }
            w.s.branches().switch(MAIN).unwrap();
            w.diverge();
            w.land(draft);
        } else {
            let gesture = w.s.begin_gesture().unwrap();
            for plan in steps {
                w.redraft(&gesture, &[], &[(0, plan)]).unwrap();
            }
            gesture.adopt().unwrap();
        }
        assert_eq!(w.parcel(0, "right"), right);
    }
}

#[test]
fn a_side_the_draft_named_keeps_its_name_once_its_plan_says_nothing() {
    let steps: Steps<'_> = &[(&[], &[(0, "a<w#1 b<w#2 n=new")]), (&[], &[(0, "a b n")])];
    everywhere(&["w=first"], steps, |w, names| {
        assert_eq!(names[1], names[2]);
        assert_eq!(w.now(names[0]["0/w"]), ["0/a", "0/b"]);
    });
}

/// The draft gives a name main has retired again, then its plan says nothing.
#[test]
fn a_name_the_draft_gave_again_lands_once_its_plan_says_nothing() {
    for (next, kept) in [("r p=p", "r"), ("r<<r+p", "r"), ("m<<r+p", "m")] {
        let w = setup(&RamDisk::new(), &["r=r p=p"]);
        let name = w.name(0, "r");
        w.plan(&[(0, "p=p")]).unwrap();
        assert!(w.now(name).is_empty());
        let draft = w.fork();
        for plan in ["r=r p=p", next, kept] {
            w.plan(&[(0, plan)]).unwrap();
        }
        w.s.branches().switch(MAIN).unwrap();
        w.diverge();
        w.land(draft);
        assert_eq!(w.names(), Names::from([(format!("0/{kept}"), name)]));
    }
}

#[test]
fn a_single_keeper_moves_without_inventing_an_absorbed_parent() {
    everywhere(
        &["right=r", ""],
        &[(&[], &[(0, ""), (1, "m<<right")])],
        |w, names| {
            assert_eq!(names[0]["0/right"], names[1]["1/m"]);
            assert_eq!(w.now(names[0]["0/right"]), ["1/m"]);
        },
    );
}

#[test]
fn moving_a_keeper_preserves_its_life_and_vacates_the_old_key() {
    let w = setup(&RamDisk::new(), &["right=r"]);
    let id = w.parcel(0, "right");
    let name = w.name(0, "right");
    w.plan(&[(0, "m<<right")]).unwrap();
    assert_eq!(w.parcel(0, "m"), id);
    assert_eq!(w.now(name), ["0/m"]);
    assert!(w.plan(&[(0, "m<<right another<<right")]).is_err());
    assert_eq!(w.names(), Names::from([("0/m".to_owned(), name)]));
}

#[test]
fn suppressed_typed_side_returns_on_its_recorded_life() {
    let w = setup(&RamDisk::new(), &["w=first"]);
    let split = &[(0, "l<w#1 r<w#2")];
    w.plan(split).unwrap();
    let id = w.parcel(0, "l");
    let name = w.name(0, "l");
    w.plan(&[(0, "r<w#2")]).unwrap();
    assert!(w.now(name).is_empty());
    assert!(w.plan(&[(0, "l<w#3 r<w#2")]).is_err());
    w.plan(split).unwrap();
    assert_eq!(w.parcel(0, "l"), id);
    assert_eq!(w.name(0, "l"), name);
}

#[test]
fn a_suppressed_split_child_returns_when_its_sibling_is_on_another_subject() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    w.plan(&[(0, "l<w#1"), (1, "r<w#2")]).unwrap();
    let left = w.parcel(0, "l");
    let names = w.names();
    w.plan(&[(0, "")]).unwrap();
    assert!(w.now(names["0/l"]).is_empty());
    assert!(w.plan(&[(0, "l<wrong#1")]).is_err());
    w.plan(&[(0, "l<w#1")]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(w.parcel(0, "l"), left);
}

#[test]
fn all_suppressed_split_sides_return_on_their_recorded_lives_after_reopen() {
    let disk = RamDisk::new();
    let w = setup(&disk, &["w=first", ""]);
    let split = &[(0, "l<w#1"), (1, "r<w#2")];
    w.plan(split).unwrap();
    let before = parcels(&w.s);
    let names = w.names();
    w.plan(&[(0, ""), (1, "")]).unwrap();
    assert!(w.names().is_empty());
    let who = w.s.principal();
    let shelves = w.shelves.clone();
    let warehouse = w.warehouse;
    w.home.checkpoint().unwrap();
    drop(w);
    let (home, runs) = open_storage(&disk);
    let s = home.session(who).unwrap();
    let w = World {
        home,
        s,
        warehouse,
        shelves,
        runs,
    };
    w.plan(split).unwrap();
    assert_eq!(parcels(&w.s), before);
    assert_eq!(w.names(), names);
}

#[test]
fn ambiguous_suppressed_split_histories_cannot_choose_an_arbitrary_life() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    w.plan(&[(0, ""), (1, "")]).unwrap();
    w.refuse(&[(0, "a<w#1")], "ambiguous split parent");
    assert!(w.names().is_empty());
}

#[test]
fn live_sibling_disambiguates_split_child_restoration_when_another_subject_shares_key() {
    for first in [0, 1] {
        let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
        let plans = [(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")];
        w.plan(&plans).unwrap();
        let names = w.names();
        let lives = parcels(&w.s);
        w.plan(&[(0, "b<w#2"), (1, "d<w#2")]).unwrap();
        w.plan(&[plans[first]]).unwrap();
        let (back, suppressed) = if first == 0 {
            ("0/a", "1/c")
        } else {
            ("1/c", "0/a")
        };
        assert_eq!(w.names()[back], names[back]);
        assert!(w.now(names[suppressed]).is_empty());
        w.plan(&plans).unwrap();
        assert_eq!(w.names(), names);
        assert_eq!(parcels(&w.s), lives);
    }
}

#[test]
fn migrating_sides_must_share_one_parent_and_respect_local_siblings() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#3")]).unwrap();
    let first = w.parcel(1, "c");
    let third = w.parcel(1, "d");
    let names = w.names();
    w.plan(&[(0, "b<w#2"), (1, "")]).unwrap();
    // The local sibling belongs to a parent that never had side 3.
    w.refuse(&[(0, "b<w#2 x<w#3")], "missing prior key");
    // Only the second parent can supply both sides to the empty shelf.
    w.plan(&[(2, "x<w#1 y<w#3")]).unwrap();
    assert_eq!(w.parcel(2, "x"), first);
    assert_eq!(w.name(2, "x"), names["1/c"]);
    assert_eq!(w.parcel(2, "y"), third);
    assert_eq!(w.name(2, "y"), names["1/d"]);
    assert!(w.now(names["0/a"]).is_empty());
}

#[test]
fn a_parent_still_held_on_another_subject_precludes_restoration() {
    let w = setup(&RamDisk::new(), &["w=first", ""]);
    w.plan(&[(0, "a<w#1 b<w#2")]).unwrap();
    let old = w.names();
    w.plan(&[(0, ""), (1, "w=second")]).unwrap();
    let second = w.parcel(1, "w");
    w.refuse(&[(0, "a<w#1 b<w#2")], "missing prior key");
    assert_eq!(w.parcel(1, "w"), second);
    assert!(old.values().all(|&name| w.now(name).is_empty()));
}

#[test]
fn an_equal_live_side_of_another_parent_is_not_a_sibling() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    let first = w.parcel(0, "a");
    let other = w.parcel(1, "c");
    w.plan(&[(0, "b<w#2"), (1, "c<w#1")]).unwrap();
    w.plan(&[(2, "x<w#1")]).unwrap();
    assert_eq!(w.parcel(2, "x"), first);
    assert_eq!(w.parcel(1, "c"), other);
}

#[test]
fn a_remote_split_cannot_veto_the_only_retired_lives_of_another_subject() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    let split = [(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")];
    w.plan(&split).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(1, "")]).unwrap();
    assert!(w.now(names["1/c"]).is_empty());
    assert!(w.now(names["1/d"]).is_empty());
    w.plan(&[split[1]]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn competing_remote_parents_cannot_veto_a_unique_retired_side() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", ""]);
    w.plan(&[(0, "a<w#1"), (2, "e<w#2")]).unwrap();
    w.plan(&[(1, "c<w#1 d<w#2")]).unwrap();
    let names = w.names();
    let lives = parcels(&w.s);
    w.plan(&[(0, "")]).unwrap();
    assert!(w.now(names["0/a"]).is_empty());
    w.plan(&[(0, "a<w#1")]).unwrap();
    assert_eq!(w.names(), names);
    assert_eq!(parcels(&w.s), lives);
}

#[test]
fn changing_remote_siblings_never_resolves_an_ambiguous_request() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second", "w=third", ""]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#5"), (2, "e<w#3 f<w#4")])
        .unwrap();
    w.plan(&[(0, "b<w#2"), (1, "d<w#5")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
    w.plan(&[(0, ""), (1, "")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
    // Sides 2 and 5 each have a unique retired match, but no common parent.
    w.refuse(&[(3, "x<w#2 y<w#5")], "missing prior key");
    w.plan(&[(0, "b<w#2")]).unwrap();
    w.refuse(&[(3, "x<w#1")], "ambiguous split parent");
}

#[test]
fn co_requested_sides_restore_one_parent_and_leave_the_other_split_intact() {
    for (first, second) in [(0, 1), (1, 0)] {
        let mut plans = ["", ""];
        plans[first] = "w=first";
        plans[second] = "w=second";
        let w = setup(&RamDisk::new(), &plans);
        let split = [(first, "a<w#1 b<w#2"), (second, "c<w#1 d<w#2")];
        w.plan(&split).unwrap();
        let names = w.names();
        let lives = parcels(&w.s);
        let a = w.parcel(first as u64, "a");
        let c = w.parcel(second as u64, "c");
        w.plan(&[(first, "b<w#2"), (second, "")]).unwrap();
        w.plan(&[split[1]]).unwrap();
        assert_ne!(
            w.parcel(second as u64, "c"),
            a,
            "{second}/c stole the life of {first}/a instead of restoring {c:?}"
        );
        assert_eq!(w.parcel(second as u64, "c"), c);
        assert!(w.now(names[&format!("{first}/a")]).is_empty());
        w.plan(&[split[0]]).unwrap();
        assert_eq!(w.names(), names);
        assert_eq!(parcels(&w.s), lives);
    }
}

#[test]
fn a_remote_sibling_cannot_decide_between_two_retired_sides() {
    let w = setup(&RamDisk::new(), &["w=first", "w=second"]);
    w.plan(&[(0, "a<w#1 b<w#2"), (1, "c<w#1 d<w#2")]).unwrap();
    w.plan(&[(0, "b<w#2"), (1, "")]).unwrap();
    w.refuse(&[(1, "c<w#1")], "ambiguous split parent");
}
