//! A draft may drop its plan once the merge or split has settled. Its names
//! still land with the lineage it gave them, or not at all.
use super::*;
use worth_query_host::Side as Keep;

const DIVERGENT: &str = "divergent emitted lineage";

fn diverges(start: &[&str], drafted: &[Plans<'_>], main: &[Plans<'_>]) {
    beside(start, drafted, main, |_, _, landed| {
        assert_eq!(landed, Err(DIVERGENT), "{drafted:?} {main:?}");
    });
}

const START: [&str; 3] = ["right=r", "l=l", "k=k"];

/// Both branches keep the parcel's name, each on a shelf of its own.
#[test]
fn a_name_both_branches_moved_never_lands_twice_once_the_plan_is_dropped() {
    let moved: Plans<'_> = &[(0, ""), (1, "m<<right+l")];
    let main: Plans<'_> = &[(0, ""), (2, "n<<right+k")];
    for next in [&[][..], &[&[(1, "m")][..]], &[&[(1, "m p=p")], &[(1, "m")]]] {
        let drafted: Vec<_> = std::iter::once(moved).chain(next.iter().copied()).collect();
        diverges(&START, &drafted, &[main]);
    }
}

/// Main split the parcel the draft absorbed.
#[test]
fn an_absorbed_parcel_main_split_never_lands_once_the_plan_is_dropped() {
    let main: Plans<'_> = &[(1, ""), (2, "k=k a<l#1 b<l#2")];
    let both: Plans<'_> = &[(0, "right<<right+l"), (1, "")];
    for next in [&[][..], &[&[(0, "right")][..]], &[&[(0, "right=r")]]] {
        let drafted: Vec<_> = std::iter::once(both).chain(next.iter().copied()).collect();
        diverges(&START, &drafted, &[main]);
    }
    // Main also moved it, or absorbed it itself.
    for main in [&[(1, ""), (2, "k=k n=l")][..], &[(1, ""), (2, "k<<k+l")]] {
        diverges(&START, &[both, &[(0, "right")]], &[main]);
    }
}

/// A parcel main took off its shelf and restored in another slot is the same
/// row again, but main moved it all the same. No conflict kept it in place.
#[test]
fn an_absorbed_parcel_main_restored_in_another_slot_never_lands() {
    let absorb: Plans<'_> = &[(0, "right<<right+l"), (1, "")];
    let drafts: [&[Plans<'_>]; 5] = [
        &[absorb],
        &[absorb, &[(0, "right")]],
        &[absorb, &[(0, "")]],
        &[&[(0, "m<<right+l"), (1, "")], &[(0, "m")]],
        &[&[(0, "m<<right+l"), (1, "")], &[(0, "")]],
    ];
    for drafted in drafts {
        diverges(&START, drafted, &[&[(1, "")], &[(2, "k=k n=l")]]);
    }
}

#[test]
fn a_split_or_merged_parcel_main_restored_in_another_slot_never_lands() {
    let start = ["v=v", "u=u", "k=k"];
    let drafts: [&[Plans<'_>]; 4] = [
        &[&[(0, "a<v#1 b<v#2")], &[(0, "")]],
        &[&[(0, ""), (1, "u=u a<v#1 b<v#2")], &[(1, "u=u a b")]],
        &[&[(0, "m<v+u"), (1, "")], &[(0, "")]],
        &[&[(0, ""), (1, "m<v+u")], &[(1, "m")]],
    ];
    for drafted in drafts {
        diverges(&start, drafted, &[&[(0, "")], &[(2, "k=k n=v")]]);
    }
}

/// Both branches split the parcel alike, so the sides have the same names.
#[test]
fn sides_both_branches_made_never_land_twice_once_the_plan_is_dropped() {
    let split = "a<w#1 b<w#2";
    for next in [&[][..], &[&[(1, "a b")][..]], &[&[(1, "a<w#1 b")]]] {
        let first: Plans<'_> = &[(0, ""), (1, split)];
        let drafted: Vec<_> = std::iter::once(first).chain(next.iter().copied()).collect();
        diverges(&["w=first", "", ""], &drafted, &[&[(0, ""), (2, split)]]);
    }
}

/// Main changed the shelf of the absorbed parcel, and its side is chosen: the
/// parcel stays as it is and the keeper lands without it.
#[test]
fn a_parcel_a_chosen_side_kept_stays_apart_from_its_drafted_keeper() {
    for (shelf, key) in KEPT {
        let w = setup(&RamDisk::new(), &START);
        let [right, l] = [w.name(0, "right"), w.name(1, "l")];
        let draft = w.fork();
        let (gone, plans) = absorbing((shelf, key), 1, false);
        w.plan(&borrowed(&plans, &gone)).unwrap();
        w.plan(&[(shelf, key)]).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.plan(&[(1, "l=l more=x")]).unwrap();
        let held = w.parcel(1, "l");
        let review =
            w.s.branches()
                .review(worth_query_host::ReviewTarget::Merge(draft))
                .unwrap();
        let mut choices = review.clone_merge().unwrap();
        let conflict = review
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Shelf::PARCELS) == Some(w.shelves[1]))
            .unwrap();
        choices.resolve(conflict, Keep::Target).unwrap();
        let preview = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert!(preview.conflicts().is_empty());
        let merged =
            w.s.branches()
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None);
        merged.unwrap();
        assert_eq!(w.now(right), [format!("{shelf}/{key}")]);
        assert_eq!((w.now(l), w.parcel(1, "l")), (vec!["1/l".to_owned()], held));
        assert_eq!(w.names().len(), 3);
    }
}

/// The same when the draft has dropped what the two parcels became.
#[test]
fn a_parcel_a_chosen_side_kept_stays_when_the_draft_dropped_what_it_became() {
    for plan in ["m<<right+l", "m<right+l", "right<<right+l"] {
        let w = setup(&RamDisk::new(), &START);
        let [right, l] = [w.name(0, "right"), w.name(1, "l")];
        let shelf = [2, 0][usize::from(plan.starts_with("right"))];
        let draft = w.fork();
        let merge = [(0, ""), (1, ""), (shelf, plan)];
        w.plan(&merge[usize::from(shelf == 0)..]).unwrap();
        w.plan(&[(shelf, "")]).unwrap();
        w.s.branches().switch(MAIN).unwrap();
        w.plan(&[(1, "l=l more=x")]).unwrap();
        let held = w.parcel(1, "l");
        let review =
            w.s.branches()
                .review(worth_query_host::ReviewTarget::Merge(draft))
                .unwrap();
        let mut choices = review.clone_merge().unwrap();
        let conflict = review
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Shelf::PARCELS) == Some(w.shelves[1]))
            .unwrap();
        choices.resolve(conflict, Keep::Target).unwrap();
        let preview = {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        };
        assert!(preview.conflicts().is_empty());
        let merged =
            w.s.branches()
                .ref_transaction()
                .unwrap()
                .land(choices.clone_merge().unwrap(), None);
        merged.unwrap();
        assert!(w.now(right).is_empty());
        assert_eq!((w.now(l), w.parcel(1, "l")), (vec!["1/l".to_owned()], held));
    }
}
