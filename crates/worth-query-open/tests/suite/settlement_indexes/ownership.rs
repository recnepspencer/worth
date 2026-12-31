use super::*;
use worth_query_decl::Ability;
use worth_query_host::SnapshotRead;

fn populated() -> (Session<Timetable>, EntityRef<Track>, EntityRef<Booking>) {
    let home = open(&RamDisk::new(), 2, Calls::default());
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let who = principal(&home, "editor", &rights);
    let s = home.session(who).unwrap();
    let ((track, first), _) = s
        .act(Run::fresh(who, Edit {}), |d, _| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            let first = d.insert(booking(track, 1, 5, 15, 0.1))?;
            Ok((track, first))
        })
        .and_then(Acted::executed)
        .unwrap();
    (s, track, first)
}

#[test]
fn preview_and_merge_rebuild_disclosed_children_on_the_target() {
    let (s, track, _) = populated();
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.insert(booking(track, 2, 7, 15, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(fork).unwrap();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.insert(booking(track, 3, 9, 15, 0.1))?;
        d.insert(marker(track, 4, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(answer(&s), [3, 0, 1, 3]);
    branches.switch(MAIN).unwrap();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(preview.conflicts().is_empty());
    assert!(s.pin().unwrap().query(Markers).unwrap().rows().is_empty());
    branches
        .merge_branch(fork, Some(preview.digest().unwrap()), None)
        .unwrap();
    assert_eq!(answer(&s), [3, 0, 1, 2, 3]);
}

fn delete_track(booking_first: bool) {
    let (s, track, first) = populated();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.insert(marker(track, 2, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    let stab = IndexProbe::Stab(Value::Int(10));
    let overlap = IndexProbe::overlapping(area(0.1)).unwrap();
    let before = s.pin().unwrap();
    assert_eq!(answer(&s), [1, 0, 1]);
    assert_eq!(before.probe::<Windows>(&stab).unwrap().len(), 1);
    assert_eq!(before.probe::<Areas>(&overlap).unwrap().len(), 1);
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        if booking_first {
            d.delete(first)?;
        }
        d.delete(track)
    })
    .and_then(Acted::executed)
    .unwrap();
    let after = s.pin().unwrap();
    assert!(after.query(Markers).unwrap().rows().is_empty());
    assert!(after.probe::<Windows>(&stab).unwrap().is_empty());
    assert!(after.probe::<Areas>(&overlap).unwrap().is_empty());
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    assert_eq!(answer(&s), [1, 0, 1]);
}

#[test]
fn deleting_a_populated_track_retracts_markers_and_indexed_spans() {
    delete_track(false);
}

#[test]
fn deleting_booking_then_track_retracts_each_child_once() {
    delete_track(true);
}

#[test]
fn merging_and_reverting_a_populated_track_delete_retract_emitted_children() {
    let (s, track, _) = populated();
    let branches = s.branches();
    let fork = branches.create("alternate").unwrap();
    s.act(Run::fresh(s.principal(), Edit {}), |d, _| {
        d.insert(Track {
            calendar: 2,
            support: 2,
        })
    })
    .and_then(Acted::executed)
    .unwrap();
    branches.switch(fork).unwrap();
    let (_, delete_receipt) = s
        .act(Run::fresh(s.principal(), Edit {}), |d, _| d.delete(track))
        .and_then(Acted::executed)
        .unwrap();
    branches.switch(MAIN).unwrap();
    let preview = branches
        .review(worth_query_host::ReviewTarget::Merge(fork))
        .unwrap();
    assert!(preview.conflicts().is_empty());
    branches
        .merge_branch(fork, Some(preview.digest().unwrap()), None)
        .unwrap();
    let stab = IndexProbe::Stab(Value::Int(10));
    assert!(s.pin().unwrap().probe::<Windows>(&stab).unwrap().is_empty());

    // Reverting the commit that created the populated track also succeeds cleanly.
    let home = open(&RamDisk::new(), 2, Calls::default());
    let rights = [EDITOR, &[Ability::Merge]].concat();
    let who = principal(&home, "editor", &rights);
    let s2 = home.session(who).unwrap();
    let (_, created) = s2
        .act(Run::fresh(who, Edit {}), |d, _| {
            let t = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            d.insert(booking(t, 1, 5, 15, 0.1))?;
            Ok(t)
        })
        .and_then(Acted::executed)
        .unwrap();
    s2.branches()
        .revert_commit(created.commit().unwrap())
        .unwrap();
    assert!(s2
        .pin()
        .unwrap()
        .probe::<Windows>(&stab)
        .unwrap()
        .is_empty());
    let _ = delete_receipt;
}

#[test]
fn hidden_populated_track_deletion_does_not_leak_in_review_merge() {
    use super::super::fixture::{grant, OWNER, VIEWER};
    use worth_query_decl::ScopeKey;
    use worth_query_host::GrantTarget;
    let hidden = ScopeKey::__from_raw_storage(7);
    let review_landed = |with_emitted_span: bool| {
        let home = open(&RamDisk::new(), 2, Calls::default());
        let editor = principal(&home, "editor", OWNER);
        grant(&home, ("secret", editor), OWNER, GrantTarget::Scope(hidden));
        let reviewer_rights = [VIEWER, &[Ability::Merge]].concat();
        let reviewer = principal(&home, "reviewer", &reviewer_rights);
        let s = home.session(editor).unwrap();
        let (hidden_track, _) = s
            .act(Run::fresh(editor, Edit {}), |d, _| {
                d.in_scope(hidden);
                let t = d.insert(Track {
                    calendar: 1,
                    support: 1,
                })?;
                if with_emitted_span {
                    d.insert(booking(t, 1, 5, 15, 0.1))?;
                }
                Ok(t)
            })
            .and_then(Acted::executed)
            .unwrap();
        let fork = s.branches().create("alternate").unwrap();
        s.act(Run::fresh(editor, Edit {}), |d, _| {
            d.insert(Track {
                calendar: 2,
                support: 2,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
        s.branches().switch(fork).unwrap();
        s.act(Run::fresh(editor, Edit {}), |d, _| d.delete(hidden_track))
            .and_then(Acted::executed)
            .unwrap();
        s.branches().switch(MAIN).unwrap();
        let review_session = home.session(reviewer).unwrap();
        let review = review_session
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(fork))
            .unwrap();
        (
            review.conflicts().len(),
            review.with_candidate(|_| Ok(())).is_ok(),
        )
    };
    assert_eq!(review_landed(false), (0, true));
    assert_eq!(review_landed(true), (0, true));
}

#[derive(WorthEntity)]
#[worth(name ="timetable.ticket",disclosed_with=Booking,via=booking,local_key=Ordinal)]
pub struct Ticket {
    pub booking: EntityRef<Booking>,
}

#[derive(WorthProducer)]
#[worth(name ="timetable.issue",subject=Booking,output=u64,emits(Ticket),rank=Booking::POSITION,owner=Booking::TRACK,reads(Booking::POSITION))]
pub struct Issue;

worth_program! {
    pub struct Nested;
    name:"timetable.nested",
    entities:[Track,Booking,Ticket],
    actions:[Edit],
    producers:[Issue],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn a_single_writer_must_emit_under_its_outermost_class() {
    let error =
        worth_query_open::HomeBuilder::<Nested>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Issue>(|_, _, _| Ok(0))
            .open()
            .err()
            .unwrap();
    let worth_query_runtime::ErrorInner::EmissionOwner(detail) =
        worth_query_runtime::error_inner(&error)
    else {
        panic!("{error:?}")
    };
    assert_eq!(
        detail.as_ref(),
        &worth_query_runtime::EmissionOwner {
            producer: "timetable.issue",
            table: "timetable.ticket",
            root: "timetable.track",
            required: "timetable.booking",
        }
    );
    assert!(error.to_string().contains("direct owner"));
}
