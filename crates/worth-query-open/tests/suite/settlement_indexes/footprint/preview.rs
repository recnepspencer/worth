//! A disclosed three-way merge must not evaluate a withheld partition.
use super::*;
use crate::suite::fixture::{grant, OWNER};
use std::sync::atomic::AtomicBool;
use worth_query_decl::Ability;
use worth_query_host::GrantTarget;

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
    let home = worth_query_open::HomeBuilder::<Model>::new(
        RamMedia::new(&RamDisk::new()),
        config().workers(ExecutionRequestPolicy::Automatic(8.try_into().unwrap())),
    )
    .bind_footprint(Booking::POSITION, 1, move |r| {
        count.fetch_add(1, SeqCst);
        if fault.load(SeqCst) {
            Footprint::Interval { low: 5, high: 2 }
        } else {
            Footprint::Keys(vec![r])
        }
    })
    .bind_row_producer::<Pocket>(|r, id, rows| {
        let track = r.read_field(id, Booking::TRACK)?;
        let area = r.read_field(id, Booking::AREA)?;
        let mut answer = r.rank()?.unwrap();
        if answer == 2 {
            for span in r
                .earlier()
                .probe::<Areas>(track, &IndexProbe::overlapping(area).unwrap())?
            {
                answer += r.read_field(span, Span::LABEL)?;
            }
        }
        rows.put(
            Ordinal(0),
            NewSpan {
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
        .act(Run::fresh(who, Edit {}), |d, _| {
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
    s.act(Run::fresh(who, Edit {}), |d, _| {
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
        s.act(Run::fresh(who, Edit {}), |d, _| {
            d.insert(booking(track, rank, 0, 2, x))
        })
        .and_then(Acted::executed)
        .unwrap();
    }
    branches.switch(MAIN).unwrap();
    // Inject a broken projection only after the source has been sealed.
    invalid.store(case == Case::Inverted, SeqCst);
    projections.store(0, SeqCst);
    let reviewer_session = home.session(reviewer).unwrap();
    let before = reviewer_session.pin().unwrap();
    let hidden = reviewer_session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    assert_eq!(projections.load(SeqCst), 0);
    let shown = branches.review(worth_query_host::ReviewTarget::Merge(source));
    assert!(projections.load(SeqCst) > 0);
    match case {
        Case::Ordinary | Case::Overlap => assert!(shown.unwrap().conflicts().is_empty()),
        Case::Inverted => assert!(
            matches!(shown, Err(ref __e) if __e.code() == "REL_SCHEMA" && __e.to_string().contains("inverted footprint interval"))
        ),
    }
    use worth_query_ops::OpsReadExt;
    let diff = hidden.with_candidate(|p| p.diff_from(&before)).ok();
    format!("{:?} {diff:?}", hidden.conflicts())
}

#[test]
fn hidden_collisions_and_invalid_bounds_leave_the_disclosed_merge_unchanged() {
    let ordinary = disclosed(Case::Ordinary);
    assert_eq!(ordinary, disclosed(Case::Overlap));
    assert_eq!(ordinary, disclosed(Case::Inverted));
}
