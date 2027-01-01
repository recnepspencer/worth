//! Both stages emit a row with a field-bound link back to its booking.
use super::*;
use std::sync::OnceLock;
use worth_query_decl::WorthRelation;
use worth_query_open::HomeBuilder;
use worth_relational::ProducerDefect;

#[derive(WorthEntity)]
#[worth(name = "shop.member", disclosed_with = Track, via = track, local_key = Ordinal)]
pub struct Member {
    pub track: EntityRef<Track>,
    #[worth(link = MembersOf)]
    pub booking: EntityRef<Booking>,
    pub label: u64,
}

#[derive(WorthRelation)]
#[worth(name = "shop.members_of", from = Member, to = Booking, max_out = 1, on_delete = block)]
pub struct MembersOf;

#[derive(WorthEntity)]
#[worth(name = "shop.copy", disclosed_with = Track, via = track, local_key = Ordinal)]
pub struct Copy {
    pub track: EntityRef<Track>,
    #[worth(link = CopyOf)]
    pub booking: EntityRef<Booking>,
    pub label: u64,
}

#[derive(WorthRelation)]
#[worth(name = "shop.copy_of", from = Copy, to = Booking, max_out = 1, on_delete = block)]
pub struct CopyOf;

#[derive(WorthProducer)]
#[worth(name = "shop.plan", subject = Booking, output = Vec<u64>, emits(Member),
    rank = Booking::POSITION, owner = Booking::TRACK, reads(Booking::{START, MARKER}),
    reads_earlier(Member::LABEL, Copy::LABEL), incoming(MembersOf, CopyOf), outgoing(MembersOf, CopyOf))]
pub struct Plan;

#[derive(WorthProducer)]
#[worth(name = "shop.cut", subject = Booking, output = u64, emits(Copy),
    rank = Booking::POSITION, owner = Booking::TRACK, footprint = Plan,
    reads(Booking::END, Member::LABEL), incoming(MembersOf))]
pub struct Cut;

#[derive(WorthProducer)]
#[worth(name = "shop.audit", subject = Booking, output = Vec<u64>,
    reads(Member::LABEL, Copy::LABEL), incoming(MembersOf, CopyOf))]
pub struct Audit;

worth_program! {
    pub struct Shop;
    name: "shop.bound_links",
    declare: [Track, Booking, Member, Copy, MembersOf, CopyOf, Plan, Cut, Audit, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, covered: bool, target: Arc<OnceLock<Id>>) -> Home<Shop> {
    let footprint = move |rank| Footprint::Keys(vec![if covered { 0 } else { rank }]);
    HomeBuilder::<Shop>::new(RamMedia::new(disk), config())
        .bind_footprint(Booking::POSITION, 1, footprint)
        .bind_stage_footprint::<Cut>(1, move |plan| footprint(plan[0]).into())
        .bind_row_producer::<Plan>(move |r, id, rows| {
            let rank = r.rank()?.unwrap();
            let start = r.read_field(id, Booking::START)?;
            if r.read_field(id, Booking::MARKER)? {
                let anchor = target.get().copied().unwrap_or(id);
                if start == 0 {
                    let _caught = r.incoming::<MembersOf>(anchor);
                } else {
                    let _caught = r.incoming::<CopyOf>(anchor);
                }
                return Ok(vec![rank, 0, 0]);
            }
            let earlier = r.earlier().subjects()?;
            let mut members = 0;
            let mut copies = 0;
            for &prior in &earlier {
                for row in r.incoming::<MembersOf>(prior)? {
                    assert_eq!(r.outgoing::<MembersOf>(row)?, [prior]);
                    members += r.earlier().read_field(row, Member::LABEL)?;
                }
                for row in r.incoming::<CopyOf>(prior)? {
                    assert_eq!(r.outgoing::<CopyOf>(row)?, [prior]);
                    copies += r.earlier().read_field(row, Copy::LABEL)?;
                }
            }
            if start != 0 {
                rows.put(
                    Ordinal(0),
                    NewMember {
                        booking: (if start < 0 { earlier[0] } else { id }).into(),
                        label: start.unsigned_abs(),
                    },
                )?;
            }
            Ok(vec![rank, members, copies])
        })
        .bind_row_producer::<Cut>(|r, id, rows| {
            let mut total = 0;
            for member in r.incoming::<MembersOf>(id)? {
                total += r.read_field(member, Member::LABEL)?;
            }
            let end = r.read_field(id, Booking::END)?;
            if end != 0 {
                rows.put(
                    Ordinal(0),
                    NewCopy {
                        booking: id.into(),
                        label: end.unsigned_abs(),
                    },
                )?;
            }
            Ok(total)
        })
        .bind_producer::<Audit>(|r, id| {
            let mut labels = Vec::new();
            for member in r.incoming::<MembersOf>(id)? {
                labels.push(r.read_field(member, Member::LABEL)?);
            }
            for copy in r.incoming::<CopyOf>(id)? {
                labels.push(r.read_field(copy, Copy::LABEL)?);
            }
            Ok(labels)
        })
        .open()
        .unwrap()
        .0
}

fn session(home: &Home<Shop>) -> Session<Shop> {
    home.session(principal(home, "designer", EDITOR)).unwrap()
}

fn track(calendar: u64) -> TimetableOp {
    TimetableOp::InsertTrack {
        scope: None,
        calendar,
        support: 1,
    }
}

fn seed(rows: &[(u64, i64, i64)]) -> Edit {
    let mut ops = vec![track(1)];
    ops.extend(
        rows.iter()
            .map(|&(rank, start, end)| booking_on_op(0, rank, start, end, 0.)),
    );
    Edit::ops(ops)
}

#[test]
fn plan_follows_its_own_earlier_members_in_both_directions() {
    let s = session(&open(&RamDisk::new(), true, Arc::default()));
    let ids = s.act(seed(&[(1, 7, 0), (2, 11, 0)])).unwrap().bookings;
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<Plan>(ids[0]).unwrap(), Some(vec![1, 0, 0]));
    assert_eq!(pin.output::<Plan>(ids[1]).unwrap(), Some(vec![2, 7, 0]));
}

#[test]
fn plan_follows_earlier_copies_from_cut_in_both_directions() {
    let s = session(&open(&RamDisk::new(), true, Arc::default()));
    let ids = s.act(seed(&[(1, 0, 13), (2, 0, 17)])).unwrap().bookings;
    let pin = s.pin().unwrap();
    assert_eq!(pin.output::<Plan>(ids[0]).unwrap(), Some(vec![1, 0, 0]));
    assert_eq!(pin.output::<Plan>(ids[1]).unwrap(), Some(vec![2, 0, 13]));
}

#[test]
fn cut_sees_current_members_and_audit_sees_both_settled_links() {
    let s = session(&open(&RamDisk::new(), false, Arc::default()));
    let ids = s.act(seed(&[(1, 7, 13), (2, 11, 17)])).unwrap().bookings;
    let pin = s.pin().unwrap();
    for (id, member, copy) in [(ids[0], 7, 13), (ids[1], 11, 17)] {
        assert_eq!(pin.output::<Cut>(id).unwrap(), Some(member));
        assert_eq!(pin.output::<Audit>(id).unwrap(), Some(vec![member, copy]));
    }
}

fn assert_refused(s: &Session<Shop>, edit: Edit, expected: ProducerDefect) {
    let head = s.pin().unwrap().commit();
    let error = s.act(edit).unwrap_err();
    assert_eq!(error.code(), "HOST_PRODUCER_DEFECT", "{error:?}");
    assert!(
        matches!(
            worth_query_runtime::error_inner(&error),
            worth_query_runtime::ErrorInner::ProducerDefect { defect, .. } if *defect == expected
        ),
        "{error:?}"
    );
    assert_eq!(s.pin().unwrap().commit(), head);
}

#[test]
fn caught_current_equal_and_later_reads_refuse_even_empty_ranges() {
    // Distinct bookings at the same rank require separate tracks.
    for (rank, label) in [(None, 0), (Some(2), 0), (Some(3), 0), (Some(3), 7)] {
        let target = Arc::<OnceLock<Id>>::default();
        let s = session(&open(&RamDisk::new(), true, target.clone()));
        let mut ops = vec![track(1), track(2)];
        if let Some(rank) = rank {
            ops.push(booking_on_op(u64::from(rank == 2), rank, label, label, 0.));
        }
        let made = s.act(Edit::ops(ops)).unwrap();
        if rank.is_some() {
            target.set(made.bookings[0]).unwrap();
        }
        let expected = if rank == Some(2) {
            ProducerDefect::OutsideClass
        } else {
            ProducerDefect::OutOfOrder
        };
        for start in [0, 1] {
            let reader = Booking {
                start,
                ..marker(made.tracks[0], 2, 0.)
            };
            assert_refused(&s, Edit::one(booking_row_op(reader)), expected);
        }
    }
}

#[test]
fn a_later_member_cannot_enter_an_earlier_range_on_build_or_edit() {
    let s = session(&open(&RamDisk::new(), true, Arc::default()));
    // A negative start links the last member to the first booking. The
    // middle plan has already consumed that booking's incoming range.
    assert_refused(
        &s,
        seed(&[(1, 7, 13), (2, 11, 17), (3, -19, 23)]),
        ProducerDefect::OutOfOrder,
    );
    let ids = s
        .act(seed(&[(1, 7, 13), (2, 11, 17), (3, 19, 23)]))
        .unwrap()
        .bookings;
    assert_eq!(
        s.pin().unwrap().output::<Plan>(ids[1]).unwrap(),
        Some(vec![2, 7, 13])
    );
    assert_refused(
        &s,
        Edit::one(TimetableOp::SetBookingStart {
            booking: ids[2],
            start: -19,
        }),
        ProducerDefect::OutOfOrder,
    );
}

#[derive(Debug, PartialEq)]
struct Snapshot {
    plan: Vec<u64>,
    cut: u64,
    audit: Vec<u64>,
    // Birth slots depend on prior withdrawals. Compare the exact linked
    // contents for each authored booking across independent builds.
    members: Vec<(Id, u64)>,
    copies: Vec<(Id, u64)>,
}

fn snapshot(s: &Session<Shop>, ids: &[Id]) -> Vec<Snapshot> {
    let pin = s.pin().unwrap();
    ids.iter()
        .map(|&id| Snapshot {
            plan: pin.output::<Plan>(id).unwrap().unwrap(),
            cut: pin.output::<Cut>(id).unwrap().unwrap(),
            audit: pin.output::<Audit>(id).unwrap().unwrap(),
            members: pin
                .neighbors_in::<MembersOf>(id, usize::MAX)
                .unwrap()
                .steps()
                .iter()
                .map(|(_, row)| {
                    let row = pin.row(row.id().unwrap()).unwrap();
                    (row.booking, row.label)
                })
                .collect(),
            copies: pin
                .neighbors_in::<CopyOf>(id, usize::MAX)
                .unwrap()
                .steps()
                .iter()
                .map(|(_, row)| {
                    let row = pin.row(row.id().unwrap()).unwrap();
                    (row.booking, row.label)
                })
                .collect(),
        })
        .collect()
}

#[test]
fn edits_retractions_and_reorders_match_fresh_settlement_through_cold_reopen() {
    for covered in [false, true] {
        let disk = RamDisk::new();
        let home = open(&disk, covered, Arc::default());
        let s = session(&home);
        let who = s.principal();
        // Insert the earliest subject last so deleting it preserves the
        // remaining authored identities in the fresh build.
        let mut rows = [(2, 11, 17), (4, 19, 23), (1, 7, 13)];
        let ids = s.act(seed(&rows)).unwrap().bookings;
        let booking = ids[2];
        for (position, start, end) in [(1, 29, 31), (1, 0, 0), (1, 37, 41), (3, 37, 41)] {
            rows[2] = (position, start, end);
            s.act(Edit::ops(vec![
                TimetableOp::SetBookingStart { booking, start },
                TimetableOp::SetBookingEnd { booking, end },
                TimetableOp::SetBookingPosition { booking, position },
            ]))
            .unwrap();
            let fresh = session(&open(&RamDisk::new(), true, Arc::default()));
            let rebuilt = fresh.act(seed(&rows)).unwrap().bookings;
            assert_eq!(snapshot(&s, &ids), snapshot(&fresh, &rebuilt));
        }
        s.act(Edit::one(TimetableOp::DeleteBooking { booking }))
            .unwrap();
        let fresh = session(&open(&RamDisk::new(), true, Arc::default()));
        let rebuilt = fresh.act(seed(&rows[..2])).unwrap().bookings;
        let expected = snapshot(&fresh, &rebuilt);
        let remaining = [ids[0], ids[1]];
        assert_eq!(snapshot(&s, &remaining), expected);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        drop(s);
        drop(home);
        disk.crash();
        let reopened = open(&disk, covered, Arc::default());
        assert_eq!(
            snapshot(&reopened.session(who).unwrap(), &remaining),
            expected
        );
    }
}

#[derive(WorthProducer)]
#[worth(name = "shop.unranked", subject = Booking, output = u64, emits(Member), incoming(MembersOf))]
pub struct Unranked;

worth_program! {
    pub struct Recursive;
    name: "shop.recursive",
    declare: [Track, Booking, Member, MembersOf, Unranked, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn assert_cycle(error: Error, length: usize) {
    let worth_query_runtime::ErrorInner::ProducerOrder {
        problem: worth_relational::OrderProblem::Cycle,
        path,
    } = worth_query_runtime::error_into_inner(error)
    else {
        panic!("expected a producer order cycle")
    };
    assert_eq!(path.len(), length);
    assert!(
        path.iter()
            .all(|step| step.reach == worth_relational::Reach::Settled),
        "{path:?}"
    );
    assert!(path
        .iter()
        .any(|step| matches!(step.observed, worth_relational::Observed::Edges { .. })));
}

#[test]
fn an_unranked_reader_of_its_own_bound_link_is_a_cycle_at_open() {
    let opened = HomeBuilder::<Recursive>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_row_producer::<Unranked>(|r, id, _| Ok(r.incoming::<MembersOf>(id)?.len() as u64))
        .open();
    assert_cycle(opened.err().unwrap(), 1);
}

#[derive(WorthProducer)]
#[worth(name = "shop.relay", subject = Booking, output = u64, rank = Booking::POSITION, owner = Booking::TRACK, footprint = Plan)]
pub struct Relay;
#[derive(WorthProducer)]
#[worth(name = "shop.last", subject = Booking, output = u64, rank = Booking::POSITION, owner = Booking::TRACK, footprint = Relay, emits(Copy))]
pub struct Last;

worth_program! {
    pub struct Indirect;
    name: "shop.indirect",
    declare: [Track, Booking, Member, Copy, MembersOf, CopyOf, Plan, Relay, Last, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn indirect_feedback_through_two_downstream_stages_is_a_cycle_at_open() {
    let opened = HomeBuilder::<Indirect>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_stage_footprint::<Relay>(1, |plan| Footprint::Keys(vec![plan[0]]).into())
        .bind_stage_footprint::<Last>(1, |rank| Footprint::Keys(vec![rank]).into())
        .bind_row_producer::<Plan>(|_, _, _| unreachable!())
        .bind_producer::<Relay>(|_, _| unreachable!())
        .bind_row_producer::<Last>(|_, _, _| unreachable!())
        .open();
    assert_cycle(opened.err().unwrap(), 3);
}
