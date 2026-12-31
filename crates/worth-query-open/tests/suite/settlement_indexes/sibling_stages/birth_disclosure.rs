//! An external reader sees a booking and its two new inspection rows.
use super::*;
use crate::suite::fixture::{grant, OWNER, VIEWER};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::ScopeKey;
use worth_query_host::GrantTarget;

#[derive(WorthEntity)]
#[worth(name = "schedule.price")]
pub struct Price {
    #[worth(sensitive)]
    pub fee: u64,
}
#[derive(WorthAction)]
#[worth(name = "schedule.set_price", writes(Price))]
pub struct SetPrice {}

#[derive(WorthProducer)]
#[worth(name ="schedule.confirm",subject=Inspection,output=i64,rank=Booking::POSITION,owner=Booking::TRACK,reads(Inspection::TIME))]
pub struct Confirm;

#[worth_query_host::action(name = "schedule.calendar.insert_price", writes(Price))]
pub fn insert_price(
    d: &mut worth_query_host::Draft<'_, Calendar, InsertPrice>,
    scope: Option<u64>,
    fee: u64,
) -> Result<worth_query_decl::EntityRef<Price>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Price { fee }),
        None => d.insert(Price { fee }),
    }
}

worth_program! {
    pub struct Calendar;
    name: "schedule.calendar",


    declare: [Track, Booking, Inspection, Span, Price, Split, Confirm, Edit, SetPrice, Checks, InsertPrice],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn births(fee: u64, extra: bool, reopen: bool) -> Result<Vec<u8>, Error> {
    sample(fee, extra, reopen, config())
}

fn sample(
    fee: u64,
    extra: bool,
    reopen: bool,
    settings: worth_query_open::HomeConfig,
) -> Result<Vec<u8>, Error> {
    let disk = RamDisk::new();
    let open = || {
        worth_query_open::HomeBuilder::<Calendar>::new(RamMedia::new(&disk), settings.clone())
            .bind_footprint(Booking::POSITION, 1, |rank| {
                worth_query_decl::lowering::Footprint::Keys(vec![rank])
            })
            .bind_row_producer::<Split>(split)
            .bind_producer::<Confirm>(|r, id| Ok(r.read_field(id, Inspection::TIME)?))
            .open()
            .unwrap()
            .0
    };
    let mut home = open();
    let owner = principal(&home, "writer", OWNER);
    let viewer = principal(&home, "external", VIEWER);
    let private = ScopeKey::named("private");
    grant(
        &home,
        ("private", owner),
        OWNER,
        GrantTarget::Scope(private),
    );
    let s = home.session(owner)?;
    let (price, _) = s
        .act(Run::fresh(InsertPrice { scope: None, fee }))?
        .executed()?;
    let (out, _) = s
        .act(Run::fresh(Edit::one(TimetableOp::InsertTrack {
            scope: None,
            calendar: 0,
            support: 1,
        })))?
        .executed()?;
    let prior = out.tracks[0];
    let hidden = if extra {
        Some(
            s.act(Run::fresh(Edit::ops(vec![
                TimetableOp::InsertTrack {
                    scope: Some(private.get()),
                    calendar: 2,
                    support: 1,
                },
                TimetableOp::InsertBookingOnTrack {
                    track_idx: 0,
                    scope: Some(private.get()),
                    position: 1,
                    start: 10,
                    end: 10,
                    area: area(0.1),
                    marker: true,
                },
            ])))?
            .executed()?
            .0
            .bookings[0],
        )
    } else {
        None
    };
    drop(s);
    if reopen {
        worth_query_ops::OpsHome::new(&home).checkpoint()?;
        drop(home);
        home = open();
    }
    let s = home.session(owner)?;
    assert_eq!(s.pin()?.view(price)?.fee, Disclosed::Present(fee));
    let (out, _) = s
        .act(Run::fresh(Edit::ops(vec![
            TimetableOp::InsertTrack {
                scope: None,
                calendar: 1,
                support: 1,
            },
            marker_on_op(0, 1, 0.1),
        ])))?
        .executed()?;
    let (track, booking) = (out.tracks[0], out.bookings[0]);
    assert_ne!(track, prior);
    let pin = home.session(viewer)?.pin()?;
    assert_eq!(pin.view(price)?.fee, Disclosed::Withheld);
    if let Some(row) = hidden {
        assert!(!pin.exists(row)?);
    }
    assert_eq!(pin.row(booking)?.track, track);
    let mut bytes = track.id().to_le_bytes().to_vec();
    bytes.extend(booking.id().to_le_bytes());
    let checks = pin
        .query_with(Checks, worth_query_host::QueryOptions::All)?
        .into_rows();
    assert_eq!(checks.len(), 2);
    for (check, time) in checks.iter().zip([10, 30]) {
        let id = check.id()?;
        let row = pin.row(id)?;
        assert_eq!((row.track, row.time), (track, time));
        bytes.extend(id.id().to_le_bytes());
    }
    Ok(bytes)
}

#[test]
fn withheld_fee_cannot_change_subsequent_births() -> Result<(), Error> {
    assert_eq!(births(30, false, false)?, births(175, false, false)?);
    Ok(())
}

#[test]
fn hidden_commit_cannot_change_subsequent_births() -> Result<(), Error> {
    assert_eq!(births(30, false, false)?, births(30, true, false)?);
    Ok(())
}

#[test]
fn reopened_private_histories_name_the_same_public_births() -> Result<(), Error> {
    let control = births(30, false, true)?;
    assert_eq!(control, births(30, false, false)?);
    assert_eq!(control, births(175, false, true)?);
    assert_eq!(control, births(30, true, true)?);
    Ok(())
}

#[test]
fn independent_homes_separate_authored_and_ranked_handles() -> Result<(), Error> {
    let fresh = || {
        sample(
            30,
            false,
            false,
            worth_query_open::HomeConfig::new(
                crate::suite::fixture::HOME,
                crate::suite::fixture::clock(),
                worth_query_open::CursorKey::new([7; 32]),
            ),
        )
    };
    let a = fresh()?;
    let b = fresh()?;
    // Previous unkeyed outputs for this fixed writer and workload,
    // captured from the public reader before switching derivations.
    let previous = [
        43, 15, 66, 9, 69, 96, 73, 3, 132, 112, 110, 48, 1, 0, 0, 0, 12, 61, 37, 193, 130, 90, 165,
        163, 27, 207, 31, 44, 1, 0, 0, 0, 79, 172, 93, 108, 179, 61, 124, 16, 249, 141, 192, 38, 0,
        0, 0, 0, 79, 172, 93, 108, 116, 95, 25, 107, 119, 82, 253, 6, 0, 0, 0, 0,
    ];
    for sample in [&a, &b] {
        assert_eq!(sample.len(), 64);
        for id in sample.as_chunks::<16>().0 {
            assert!(!previous.as_chunks::<16>().0.contains(id));
        }
    }
    for (one, two) in a.as_chunks::<16>().0.iter().zip(b.as_chunks::<16>().0) {
        assert_ne!(one, two);
    }
    Ok(())
}
