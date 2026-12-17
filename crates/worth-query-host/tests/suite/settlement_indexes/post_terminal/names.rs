//! A terminal writer reads the names an earlier terminal stage gave its
//! caps, and only those: a caught name read of its own or a later stage
//! still refuses the commit, whether the cap still holds the name or its
//! name has retired.
use super::*;
use worth_id::EntityId;
use worth_query_host::{EntityName, NameSelection, ResolvedName};

/// The cap whose name `Roll` reads, once armed, and each answer it got.
static ARMED: Mutex<Option<(EntityId, EntityName)>> = Mutex::new(None);
static ANSWERS: Mutex<Vec<Result<bool, String>>> = Mutex::new(Vec::new());

fn answer(found: Result<bool, Unproduced>) {
    let found = found.map_err(|e| format!("{e:?}"));
    ANSWERS.lock().unwrap().push(found);
}

fn name_of_cap(r: &mut ProducerReads<'_, '_, '_>, _: EntityRef<Track>) {
    let armed = *ARMED.lock().unwrap();
    if let Some((cap, name)) = armed {
        answer(r.name_of(cap).map(|found| found == Some(name)));
    }
}

fn resolve_cap(r: &mut ProducerReads<'_, '_, '_>, _: EntityRef<Track>) {
    let armed = *ARMED.lock().unwrap();
    if let Some((cap, name)) = armed {
        let found = r.resolve_name(name, NameSelection::AllDescendants);
        answer(found.map(|held| held == ResolvedName::Exact(cap)));
    }
}

fn resolve_retired_cap(r: &mut ProducerReads<'_, '_, '_>, _: EntityRef<Track>) {
    let armed = *ARMED.lock().unwrap();
    if let Some((_, name)) = armed {
        let found = r.resolve_name(name, NameSelection::AllDescendants);
        answer(found.map(|held| matches!(held, ResolvedName::Retired { .. })));
    }
}

/// Lays out one piece with its caps while `Roll` reads nothing, then arms
/// `attempt` on the first cap and moves the tile so `Roll` runs again. When
/// `retired`, the piece's seal first retires that cap's name, in a commit
/// in which `Roll` reads none.
fn read_cap_name(seal: u16, attempt: Attempt, retired: bool) -> Result<(), Error> {
    *ARMED.lock().unwrap() = None;
    ANSWERS.lock().unwrap().clear();
    let plan = Plan {
        seal,
        attempt: Some((Writer::Roll, attempt)),
        ..Plan::staged()
    };
    let home = tiling(&RamDisk::new(), 1, &plan).unwrap();
    let s = home.session(principal(&home, "editor", EDITOR)).unwrap();
    let track = track(&s, 1);
    let (laid, booked) = arrange(&s, |d| {
        let laid = d.insert(tile(track, 0, 0.1))?;
        Ok((laid, d.insert(booking(track, 1, 5, 35, 0.1))?))
    })
    .unwrap();
    let pin = s.pin().unwrap();
    let caps = pin.query(AllCaps).unwrap();
    let cap = caps.rows()[0].id().unwrap().id();
    let name = pin.name_of(cap).unwrap().unwrap();
    if retired {
        plan.retire.store(true, std::sync::atomic::Ordering::SeqCst);
        arrange(&s, |d| d.set(booked, Booking::END, 36)).unwrap();
    }
    let pin = s.pin().unwrap();
    *ARMED.lock().unwrap() = Some((cap, name));
    let before = pin.commit();
    let moved = arrange(&s, |d| d.set(laid, Tile::START, 2));
    if moved.is_err() {
        assert_eq!(s.pin().unwrap().commit(), before);
    }
    moved
}

#[test]
fn a_terminal_writer_reads_only_the_names_of_strictly_earlier_stages() {
    let attempts = [(name_of_cap as Attempt, false), (resolve_cap, false)];
    for (attempt, retired) in attempts
        .into_iter()
        .chain([(resolve_retired_cap as Attempt, true)])
    {
        read_cap_name(1, attempt, retired).unwrap();
        let answers = ANSWERS.lock().unwrap().clone();
        assert_eq!(answers.last(), Some(&Ok(true)), "{answers:?}");
        for seal in [2, 3] {
            let refused = read_cap_name(seal, attempt, retired);
            assert!(
                matches!(&refused, Err(Error::ProducerRefused { reason })
                    if reason.contains("strict predecessor order")),
                "{seal}: {refused:?}"
            );
        }
    }
}
