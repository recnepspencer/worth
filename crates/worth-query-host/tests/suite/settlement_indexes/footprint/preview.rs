//! A disclosed three-way merge must not evaluate a withheld partition.
use super::*;
use crate::suite::fixture::{grant, OWNER};
use std::sync::atomic::AtomicBool;
use worth_query_host::{Ability, GrantTarget, Resolutions};

#[derive(Clone, Copy, PartialEq)]
enum Case {
    Ordinary,
    Overlap,
    Inverted,
}
fn disclosed(case: Case) -> String {
    let invalid = Arc::new(AtomicBool::new(false));
    let fault = invalid.clone();
    let projections = Arc::new(AtomicUsize::new(0));
    let count = projections.clone();
    let home = Home::<Model>::builder(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .footprint(Booking::POSITION, move |r| {
        count.fetch_add(1, SeqCst);
        if fault.load(SeqCst) {
            Footprint::Interval { low: 5, high: 2 }
        } else {
            Footprint::Keys(vec![r])
        }
    })
    .produce_rows::<Pocket, Booking>(|r, id, rows| {
        let track = r.field(id, Booking::TRACK)?;
        let area = r.field(id, Booking::AREA)?;
        let mut answer = r.rank()?.unwrap();
        if answer == 2 {
            for span in r.probe_earlier::<Areas>(track, &IndexProbe::overlapping(area).unwrap())? {
                answer += r.field(span, Span::LABEL)?;
            }
        }
        rows.put(
            b"slot",
            Span {
                track,
                area,
                start: 0,
                end: 2,
                label: answer,
            },
        )?;
        Ok(answer)
    })
    .open()
    .unwrap()
    .0;
    let who = principal(&home, "owner", OWNER);
    let reviewer = principal(&home, "reviewer", &[Ability::Merge]);
    let s = home.session(who).unwrap();
    let (track, _) = s
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(Track {
                calendar: 1,
                support: 1,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let branches = s.branches();
    let source = branches.create("proposals").unwrap();
    grant(
        &home,
        ("review", reviewer),
        &[Ability::Read],
        GrantTarget::Branch(source),
    );
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
        d.insert(Track {
            calendar: 2,
            support: 1,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(source).unwrap();
    // Lawful one-at-a-time edits arrive together on the target.
    for rank in 1..=2 {
        let x = if case == Case::Overlap {
            1.
        } else {
            rank as f64
        };
        s.act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.insert(booking(track, rank, 0, 2, x))
        })
        .and_then(Acted::executed)
        .unwrap();
    }
    branches.switch(MAIN).unwrap();
    // Inject a broken projection only after the source has been sealed.
    invalid.store(case == Case::Inverted, SeqCst);
    projections.store(0, SeqCst);
    let choices = Resolutions::new();
    let hidden = home
        .session(reviewer)
        .unwrap()
        .branches()
        .preview_merge(source, &choices)
        .unwrap();
    assert_eq!(projections.load(SeqCst), 0);
    let shown = branches.preview_merge(source, &choices);
    assert!(projections.load(SeqCst) > 0);
    match case {
        Case::Ordinary => assert!(shown.unwrap().conflicts().is_empty()),
        Case::Overlap => assert!(matches!(shown, Err(Error::FootprintViolation))),
        Case::Inverted => assert!(
            matches!(shown,Err(Error::Relational(e)) if matches!(*e,worth_relational::Error::Schema("inverted footprint interval")))
        ),
    }
    format!("{:?} {:?}", hidden.conflicts(), hidden.landed_values())
}

#[test]
fn hidden_collisions_and_invalid_bounds_leave_the_disclosed_merge_unchanged() {
    let ordinary = disclosed(Case::Ordinary);
    assert_eq!(ordinary, disclosed(Case::Overlap));
    assert_eq!(ordinary, disclosed(Case::Inverted));
}
