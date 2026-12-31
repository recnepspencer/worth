//! Both ends of a merged link can be emitted rows. The link stands only
//! if the merged layouts place them both.
use super::*;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsReadExt;

#[test]
fn a_tie_from_a_stud_main_retired_cannot_supply_an_arrival() {
    land(Tied::Retired);
}

#[test]
fn a_tie_from_a_stud_only_the_merge_omits_cannot_supply_an_arrival() {
    land(Tied::Omitted);
}

#[test]
fn a_tie_from_a_stud_a_later_layout_emits_keeps_its_endpoint_through_a_miss() {
    land(Tied::Later);
}

/// What the merged layouts make of `a`, the stud tied to `z`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tied {
    Retired,
    Omitted,
    Later,
}

fn stud(s: &Session<Authored>, key: &str) -> Option<EntityRef<Stud>> {
    let pin = s.pin().unwrap();
    let page = pin.query(Studs).unwrap();
    let mut ids = page.rows().iter().map(|row| row.id().unwrap());
    ids.find(|&id| pin.row(id).unwrap().key.as_str() == key)
}

fn land(tied: Tied) {
    let Landing {
        s,
        first,
        last,
        seen,
        ..
    } = setup(Route::Probe);
    let who = s.principal();
    let branches = s.branches();
    let later = tied == Tied::Later;
    let ((near, far), _) = s
        .act(Run::fresh(who, Annotate {}), |d, _| {
            // An unnamed z holds its slot, a named one leaves only its name.
            d.set(last, Member::BIAS, if later { 2 } else { 1 })?;
            let frame = d.insert(Frame { revision: 0 })?;
            let member = |position, plan| Member {
                frame,
                position,
                plan: text(plan),
                pegs: text(""),
                host: None,
                after: None,
                bias: 0,
            };
            let near = d.insert(member(0, if later { "" } else { "a:1" }))?;
            Ok((near, d.insert(member(4, ""))?))
        })
        .and_then(Acted::executed)
        .unwrap();
    let z = stud(&s, "z").unwrap();
    assert_eq!(s.pin().unwrap().name_of(z.id()).unwrap().is_none(), later);

    let draft = branches.create("plans").unwrap();
    branches.switch(draft).unwrap();
    if later {
        s.act(Run::fresh(who, Annotate {}), |d, _| {
            d.set(far, Member::PLAN, text("a:12"))
        })
        .and_then(Acted::executed)
        .unwrap();
    }
    let a = stud(&s, "a").unwrap();
    s.act(Run::fresh(who, Fasten {}), |d, _| {
        d.set(first, Member::PLAN, text("t:2"))?;
        if tied == Tied::Omitted {
            d.set(near, Member::PLAN, text("a:1|"))?;
        }
        let plan = if later { "z:9" } else { "y:8=z0|y:8" };
        d.set(last, Member::PLAN, text(plan))?;
        d.relate::<Tie>(a, z)
    })
    .and_then(Acted::executed)
    .unwrap();
    let source = s.pin().unwrap();
    assert!(source.exists(a).unwrap() && source.exists(z).unwrap());
    assert!(source.edge::<Tie>(a, z).unwrap());

    branches.switch(MAIN).unwrap();
    s.act(Run::fresh(who, Annotate {}), |d, _| {
        match tied {
            Tied::Retired => d.set(near, Member::PLAN, text(""))?,
            Tied::Omitted => d.set(near, Member::BIAS, 1)?,
            Tied::Later => {}
        }
        d.set(last, Member::BIAS, 0)
    })
    .and_then(Acted::executed)
    .unwrap();
    let target = s.pin().unwrap();
    assert!(!target.exists(z).unwrap());
    assert_eq!(target.exists(a).unwrap(), tied == Tied::Omitted);

    seen.lock().unwrap().clear();
    branches.merge_branch(draft, None, None).unwrap();
    let mut steps = seen.lock().unwrap().clone();
    steps.dedup();
    assert_eq!(steps, [Step::Original, Step::Empty, Step::Original]);
    let pin = s.pin().unwrap();
    if later {
        assert_eq!((stud(&s, "a"), stud(&s, "z")), (Some(a), Some(z)));
        assert_eq!(pin.name_of(z.id()).unwrap(), None);
        assert!(pin.edge::<Tie>(a, z).unwrap());
    } else {
        assert!(!pin.exists(a).unwrap());
        let y = stud(&s, "y").unwrap();
        assert_eq!(
            (y != z, pin.name_of(y.id()).unwrap()),
            (true, None),
            "retired {z:?}, current {y:?}"
        );
        assert!(!pin.exists(z).unwrap());
    }
}
