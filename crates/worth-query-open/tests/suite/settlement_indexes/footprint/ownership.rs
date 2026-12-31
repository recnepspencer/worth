//! Adjacency belongs to the emitting invocation, including the reverse
//! edge on a live target. Prefix scans see graph-only rank postings.
use super::*;
use std::sync::OnceLock;
use worth_query_host::SnapshotRead;
use worth_query_ops::OpsCommittedExt;

#[derive(worth_query_decl::WorthRelation)]
#[worth(name="links.track",from=Span,to=Track)]
pub struct Located;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="links.booking",from=Span,to=Booking)]
pub struct Targets;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="links.predecessor",from=Booking,to=Booking)]
pub struct Predecessor;

#[derive(WorthProducer)]
#[worth(name="links.build", subject = Booking, output=u64, emits(Span,Located,Targets,Predecessor), rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{START, TRACK}, Track::CALENDAR))]
pub struct Build;
#[derive(WorthProducer)]
#[worth(name="links.count", subject = Booking, output=u64, rank=Booking::POSITION, owner=Booking::TRACK, reads(Booking::{START, TRACK}, Span::LABEL, Track::CALENDAR), incoming(Located, Predecessor, Targets), uses(Build))]
pub struct Count;
#[derive(WorthProducer)]
#[worth(name="links.prefix", subject = Span, output=u64, emits(Marker), rank=Booking::POSITION, owner=Booking::TRACK, reads(Span::LABEL))]
pub struct Prefix;

#[derive(WorthQuery)]
#[worth(name="links.spans",from=Span,public,order_by(label))]
pub struct Spans;

#[derive(Clone, Default)]
pub struct LinksHooks {
    dest: Destination,
}

#[worth_query_host::action(
    name = "links.seed",
    writes(Track, Booking),
    with = LinksHooks
)]
pub fn seed_links(
    d: &mut worth_query_host::Draft<'_, Links, SeedLinks>,
    hooks: &LinksHooks,
    retract: bool,
    capture_clean: bool,
) -> Result<(EntityRef<Booking>, EntityRef<Booking>), Error> {
    let track = d.insert(Track {
        calendar: 1,
        support: 1,
    })?;
    let clean = d.insert(booking(track, 0, 0, 1, 0.1))?;
    let a = d.insert(booking(track, 1, i64::from(retract), 2, 0.1))?;
    let b = d.insert(booking(track, 2, 0, 2, 0.1))?;
    hooks
        .dest
        .set(if capture_clean { clean } else { a })
        .unwrap();
    Ok((a, b))
}

worth_program! {
    pub struct Links;
    name:"links.program",
    resources: [LinksHooks],
    declare: [Track,Booking,Span,Marker, Build,Count,Prefix, Edit, SeedLinks, Spans, Located,Targets,Predecessor],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Copy)]
enum Read {
    Owner,
    Later,
    Target,
    Own,
    Prefix,
    Cold,
    Independent,
}
type Destination = Arc<OnceLock<EntityRef<Booking>>>;

fn open_links(disk: &RamDisk, read: Read, destination: Destination) -> Home<Links> {
    let target = destination.clone();
    let hooks = LinksHooks {
        dest: destination.clone(),
    };
    let policy = ExecutionRequestPolicy::Automatic(8.try_into().unwrap());
    worth_query_open::HomeBuilder::<Links>::new(RamMedia::new(disk), config().workers(policy))
        .provide(hooks)
        .bind_footprint(Booking::POSITION, 1, |rank| Footprint::Keys(vec![rank]))
        .bind_row_producer::<Build>(move |r, id, rows| {
            let position = r.rank()?.unwrap();
            let start = r.read_field(id, Booking::START)?;
            let track = r.read_field(id, Booking::TRACK)?;
            if start > 0 {
                let span = rows.put(
                    Ordinal(0),
                    NewSpan {
                        start,
                        end: 5,
                        label: position,
                        area: area(0.1),
                    },
                )?;
                match read {
                    Read::Owner | Read::Cold if position == 1 => {
                        rows.link::<Located>(span.into(), track.into())?
                    }
                    Read::Later if position == 2 => {
                        rows.link::<Located>(span.into(), track.into())?
                    }
                    Read::Target if position == 1 => {
                        rows.link::<Predecessor>(id.into(), (*target.get().unwrap()).into())?
                    }
                    Read::Own if position == 2 => {
                        rows.link::<Targets>(span.into(), (*target.get().unwrap()).into())?
                    }
                    Read::Owner
                    | Read::Later
                    | Read::Cold
                    | Read::Own
                    | Read::Target
                    | Read::Prefix
                    | Read::Independent => {}
                }
            }
            Ok(position)
        })
        .bind_producer::<Count>(move |r, id| {
            let reader = if matches!(read, Read::Later) { 1 } else { 2 };
            if r.rank()? != Some(reader) || r.read_field(id, Booking::START)? == 0 {
                return Ok(0);
            }
            let track = r.read_field(id, Booking::TRACK)?;
            let count = match read {
                Read::Cold | Read::Later | Read::Owner => {
                    if matches!(read, Read::Cold) {
                        // New read of a cold, unchanged node after the first
                        // layer has already published the reverse edge.
                        let _ = r.output::<Build>(*destination.get().unwrap())?;
                    }
                    r.incoming::<Located>(track)?.len()
                }
                Read::Target => r
                    .incoming::<Predecessor>(*destination.get().unwrap())?
                    .len(),
                Read::Own => r.incoming::<Targets>(*destination.get().unwrap())?.len(),
                Read::Independent => {
                    return Ok(1 + r
                        .output::<Build>(*destination.get().unwrap())?
                        .unwrap_or(99))
                }
                Read::Prefix => 0,
            };
            Ok(count as u64)
        })
        .bind_row_producer::<Prefix>(move |r, id, _| {
            if matches!(read, Read::Prefix) && r.read_field(id, Span::LABEL)? == 2 {
                return Ok(r.earlier().subjects()?.len() as u64);
            }
            Ok(0)
        })
        .open()
        .unwrap()
        .0
}

fn exercise(read: Read, retract: bool, cold: bool) -> Result<u64, Error> {
    let disk = RamDisk::new();
    let dest = Destination::default();
    let home = open_links(&disk, read, dest.clone());
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who)?;
    let capture_clean = matches!(read, Read::Cold | Read::Target | Read::Independent);
    let ((a, b), _) = s
        .act(Run::fresh(SeedLinks {
            retract,
            capture_clean,
        }))?
        .executed()?;
    drop(s);
    let home = if cold {
        worth_query_ops::OpsHome::new(&home).checkpoint()?;
        drop(home);
        open_links(&disk, read, dest)
    } else {
        home
    };
    let s = home.session(who)?;
    let change = s.act(Run::fresh(Edit::ops(vec![
        TimetableOp::SetBookingStart {
            booking: a,
            start: if retract { 0 } else { 2 },
        },
        TimetableOp::SetBookingStart {
            booking: b,
            start: 2,
        },
    ])));
    let (_, receipt) = change?.executed()?;
    assert_eq!(receipt.derived().footprint_updates, 2);
    let pin = s.pin()?;
    if matches!(read, Read::Prefix) {
        let last = pin.query(Spans)?.rows().last().unwrap().id()?;
        return Ok(pin.output::<Prefix>(last)?.unwrap());
    }
    Ok(pin.output::<Count>(b)?.unwrap())
}

#[test]
fn reverse_edge_on_an_unranked_owner_exposes_the_sibling_write() {
    assert_eq!(exercise(Read::Owner, false, false).unwrap(), 1);
}
#[test]
fn a_reverse_range_cannot_admit_a_later_writer() {
    let result = exercise(Read::Later, false, false);
    assert!(
        matches!(
            &result,
            Err(__e) if __e.code() == "HOST_PRODUCER_DEFECT"),
        "{result:?}"
    );
}

#[test]
fn reverse_edge_on_a_ranked_target_belongs_to_the_publishing_booking() {
    assert_eq!(exercise(Read::Target, false, false).unwrap(), 1);
}
#[test]
fn linking_a_child_to_an_earlier_booking_can_read_back_its_own_edge() {
    assert_eq!(exercise(Read::Own, false, false).unwrap(), 1);
}
#[test]
fn scanning_an_emitted_prefix_detects_inserted_and_retracted_rank_postings() {
    for retract in [false, true] {
        assert_eq!(
            exercise(Read::Prefix, retract, false).unwrap(),
            u64::from(!retract)
        );
    }
}
#[test]
fn expanding_a_cold_read_preserves_the_first_layers_reverse_edge() {
    for cold in [false, true] {
        assert_eq!(exercise(Read::Cold, false, cold).unwrap(), 1);
    }
}

#[test]
fn loading_a_new_clean_input_preserves_the_wave_and_projects_each_edit_once() {
    assert_eq!(exercise(Read::Independent, false, true).unwrap(), 1);
}
