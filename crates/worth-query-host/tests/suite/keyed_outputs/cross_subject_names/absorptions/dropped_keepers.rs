//! What a name absorbed leads to it even after its parcel has left. A draft
//! that dropped the keeper lands that too, so the name can return with it.
use super::super::refusals::MISSING;
use super::*;

const GONE: &str = "a split or merge consumed this name";

#[test]
fn absorption_consumes_a_producer_name_even_without_split_roles() {
    let w = setup(&RamDisk::new(), &["right=$r l=$l"]);
    let absorbed = w.name(0, "l");
    w.plan(&[(0, "right<<right+l")]).unwrap();
    w.refuse(&[(0, "right l=$l")], GONE);
    assert_eq!(w.now(absorbed), ["0/right"]);
}

/// Every path ends with the same names leading to the returned keeper, and
/// none of those it absorbed can be born again.
fn returns(start: &[&str], steps: Steps<'_>, back: Plans<'_>, kept: &str, lost: &[&str]) {
    everywhere(start, steps, |w, names| {
        let at = |key: &str| names.iter().find_map(|n| n.get(key)).copied().unwrap();
        for key in [&[kept], lost].concat() {
            assert!(w.now(at(key)).is_empty(), "{key}");
        }
        for key in lost {
            let birth = format!("again={}", key.split_once('/').unwrap().1);
            w.refuse(&[(w.shelves.len() - 1, &birth)], GONE);
        }
        w.plan(back).unwrap();
        for key in [&[kept], lost].concat() {
            assert_eq!(w.now(at(key)), [kept], "{key}");
        }
    });
}

#[test]
fn a_keeper_the_draft_dropped_returns_with_all_it_absorbed() {
    let back: Plans<'_> = &[(0, "right=r")];
    let drop: Plans<'_> = &[(0, "")];
    for between in [
        None,
        Some("right"),
        Some("right=r"),
        Some("right<<right+l p=p"),
    ] {
        let first: Plans<'_> = &[(0, "right<<right+l")];
        let next = between.map(|plan| [(0, plan)]);
        let mut steps = vec![(&[][..], first)];
        steps.extend(next.iter().map(|plans| (&[][..], &plans[..])));
        steps.push((&[], drop));
        returns(&["right=r l=l", ""], &steps, back, "0/right", &["0/l"]);
    }
    // The absorbed parcel left another shelf, or a deleted one.
    for (gone, plans) in [
        (&[][..], &[(0, "right<<right+l"), (1, "")][..]),
        (&[1], &[(0, "right<<right+l")]),
    ] {
        let steps: Steps<'_> = &[(gone, plans), (&[], drop)];
        returns(&["right=r", "l=l", ""], steps, back, "0/right", &["1/l"]);
    }
}

/// Each keeper was itself absorbed, and the last one left.
#[test]
fn a_chain_of_absorptions_returns_with_its_last_keeper() {
    let steps: Steps<'_> = &[
        (&[], &[(0, "l<<l+k right=r")]),
        (&[], &[(0, "right<<right+l")]),
        (&[], &[(0, "")]),
    ];
    let back: Plans<'_> = &[(0, "right=r")];
    returns(
        &["right=r l=l k=k", ""],
        steps,
        back,
        "0/right",
        &["0/l", "0/k"],
    );
}

/// The absorbed parcel stays consumed when its keeper split and both sides
/// have left.
#[test]
fn an_absorbed_name_stays_consumed_when_its_keepers_sides_have_left() {
    let steps: Steps<'_> = &[
        (&[], &[(0, "right<<right+l")]),
        (&[], &[(0, "a<right#1 b<right#2")]),
        (&[], &[(0, "")]),
    ];
    everywhere(&["right=r l=l"], steps, |w, names| {
        for (key, birth) in [("0/right", "right=r"), ("0/l", "l=l")] {
            assert!(w.now(names[0][key]).is_empty());
            w.refuse(&[(0, birth)], GONE);
        }
    });
}

/// Main dropped the keeper, the absorbed parcel, or both meanwhile.
#[test]
fn a_dropped_keeper_lands_beside_whatever_main_dropped() {
    let drafted: &[Plans<'_>] = &[&[(0, "right<<right+l"), (1, "")], &[(0, "")]];
    let mains: [&[Plans<'_>]; 3] = [&[&[(0, "")]], &[&[(1, "")]], &[&[(0, ""), (1, "")]]];
    for main in mains {
        beside(&["right=r", "l=l"], drafted, main, |w, names, landed| {
            assert_eq!(landed, Ok(()));
            w.refuse(&[(1, "l=l")], GONE);
            w.plan(&[(0, "right=r")]).unwrap();
            for key in ["0/right", "1/l"] {
                assert_eq!(w.now(names[0][key]), ["0/right"], "{main:?}");
            }
        });
    }
}

/// Main moved or split the keeper the draft dropped, or the absorbed parcel.
#[test]
fn a_dropped_keeper_never_lands_over_what_main_made_of_either_parcel() {
    let drafted: &[Plans<'_>] = &[&[(0, "right<<right+l"), (1, "")], &[(0, "")]];
    let mains: [Plans<'_>; 4] = [
        &[(0, ""), (2, "n<<right+k")],
        &[(0, ""), (2, "k=k a<right#1 b<right#2")],
        &[(1, ""), (2, "k=k a<l#1 b<l#2")],
        &[(1, ""), (2, "k<<k+l")],
    ];
    for main in mains {
        let start = ["right=r", "l=l", "k=k"];
        beside(&start, drafted, &[main], |w, _, landed| {
            assert_eq!(landed, Err("divergent emitted lineage"), "{main:?}");
            w.refuse(&[(2, "m<<gone+k")], MISSING);
        });
    }
}

/// A parcel born in the draft absorbed one of main's and left with it.
#[test]
fn a_keeper_born_and_dropped_in_the_draft_still_returns_with_what_it_absorbed() {
    let steps: Steps<'_> = &[
        (&[], &[(0, "l=l n=new")]),
        (&[], &[(0, "n<<n+l")]),
        (&[], &[(0, "")]),
    ];
    let back: Plans<'_> = &[(0, "n=new")];
    returns(&["l=l", ""], steps, back, "0/n", &["0/l"]);
}

/// A plain split or merge consumes its parcels for good as well, also once
/// the draft dropped all they became.
#[test]
fn a_split_or_merged_parcel_stays_consumed_when_all_it_became_has_left() {
    let merged: &[Plans<'_>] = &[&[(0, "m<v+u")]];
    let split: &[Plans<'_>] = &[&[(0, "a<v#1 b<v#2 u=u")]];
    let twice: &[Plans<'_>] = &[split[0], &[(0, "a n<b+u")], &[(0, "c<n#1 d<n#2")]];
    let moved: &[Plans<'_>] = &[split[0], &[(0, ""), (1, "n<b+u x<a#1 y<a#2")]];
    for made in [merged, split, twice, moved] {
        let both = [(0, ""), (1, "")];
        let mut drafted = made.to_vec();
        drafted.push(&both);
        let lost = ["v", "u"].map(|key| format!("{key}={key}"));
        let lost = &lost[..1 + usize::from(made != split)];
        let check = |w: &World, names: &[Names]| {
            for birth in lost {
                w.refuse(&[(2, birth)], GONE);
            }
            assert!(w.now(names[0]["0/v"]).is_empty());
        };
        let steps: Vec<_> = drafted.iter().map(|&plans| (&[][..], plans)).collect();
        everywhere(&["v=v u=u", "", ""], &steps, check);

        // Main dropped the parcels too, or moved one, or split it.
        let start = ["v=v u=u", "", "k=k"];
        beside(&start, &drafted, &[&[(0, "")]], |w, names, landed| {
            assert_eq!(landed, Ok(()));
            check(w, names);
        });
        for main in ["k<<k+v", "k=k n=v", "k=k x<v#1 y<v#3"] {
            let main: Plans<'_> = &[(0, ""), (2, main)];
            beside(&start, &drafted, &[main], |_, _, landed| {
                assert_eq!(landed, Err("divergent emitted lineage"), "{main:?}");
            });
        }
    }
}

/// Both branches split the parcel alike and the draft dropped its halves.
/// Main's halves are its own, so they stay.
#[test]
fn halves_only_the_draft_dropped_stay_where_main_made_them() {
    let drafted: &[Plans<'_>] = &[&[(0, "a<v#1 b<v#2")], &[(0, "")]];
    let main: Plans<'_> = &[(0, ""), (1, "x<v#1 y<v#2")];
    beside(&["v=v", ""], drafted, &[main], |w, names, landed| {
        assert_eq!(landed, Ok(()));
        assert_eq!(w.now(names[0]["0/v"]), ["1/x", "1/y"]);
        assert_eq!(w.now(names[1]["0/a"]), ["1/x"]);
    });
}
