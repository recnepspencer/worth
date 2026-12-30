//! An external reader sees a booking and its two new inspection rows.
use super::*;
use crate::suite::fixture::{grant, OWNER, VIEWER};
use worth_query_decl::Disclosed;
use worth_query_host::{GrantTarget, ScopeKey};

#[derive(WorthSchema)]
#[worth(entity = "schedule.price")]
pub struct Price {
    #[worth(sensitive)]
    pub fee: u64,
}
#[derive(WorthAction)]
#[worth(action = "schedule.set_price", writes(Price))]
pub struct SetPrice {}

#[derive(WorthProducer)]
#[worth(producer="schedule.confirm",subject=Inspection,output=i64,rank=Booking::POSITION,owner=Booking::TRACK,reads(Inspection::TIME))]
pub struct Confirm;

worth_program! {
    pub struct Calendar;
    name: "schedule.calendar",
    entities: [Track, Booking, Inspection, Span, Price],
    actions: [Edit, SetPrice],
    producers: [Split, Confirm],
    queries: [Checks],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn births(fee: u64, extra: bool, reopen: bool) -> Result<Vec<u8>, Error> {
    let disk = RamDisk::new();
    let open = || {
        Home::<Calendar>::builder(RamMedia::new(&disk), config())
            .footprint(Booking::POSITION, |rank| {
                worth_query_decl::Footprint::Keys(vec![rank])
            })
            .produce_rows::<Split>(split)
            .produce::<Confirm>(|r, id| Ok(r.field(id, Inspection::TIME)?))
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
        .act::<SetPrice, _>(Run::Fresh, owner, None, |d| d.insert(Price { fee }))?
        .executed()?;
    let (prior, _) = s
        .act::<Edit, _>(Run::Fresh, owner, None, |d| {
            d.insert(Track {
                calendar: 0,
                support: 1,
            })
        })?
        .executed()?;
    let hidden = if extra {
        Some(
            s.act::<Edit, _>(Run::Fresh, owner, None, |d| {
                d.in_scope(private);
                let track = d.insert(Track {
                    calendar: 2,
                    support: 1,
                })?;
                d.insert(marker(track, 1, 0.1))
            })?
            .executed()?
            .0,
        )
    } else {
        None
    };
    drop(s);
    if reopen {
        home.checkpoint()?;
        drop(home);
        home = open();
    }
    let s = home.session(owner)?;
    assert_eq!(s.pin()?.view(price)?.fee, Disclosed::Present(fee));
    let ((track, booking), _) = s
        .act::<Edit, _>(Run::Fresh, owner, None, |d| {
            let track = d.insert(Track {
                calendar: 1,
                support: 1,
            })?;
            Ok((track, d.insert(marker(track, 1, 0.1))?))
        })?
        .executed()?;
    assert_ne!(track, prior);
    let pin = home.session(viewer)?.pin()?;
    assert_eq!(pin.view(price)?.fee, Disclosed::Withheld);
    if let Some(row) = hidden {
        assert!(!pin.exists(row)?);
    }
    assert_eq!(pin.row(booking)?.track, track);
    let mut bytes = track.id().to_le_bytes().to_vec();
    bytes.extend(booking.id().to_le_bytes());
    let checks = pin.query_all(Checks)?;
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
