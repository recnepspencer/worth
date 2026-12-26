//! Declared expiring home records require explicit expiry via
//! `Draft::write_expiring_record`, enumerate via native ordered prefix range
//! scans (`Draft::scan_records` / `HomeRecords::scan_prefix`), hide expired
//! rows at read time, and reclaim expired rows in bounded batches through the
//! Maintenance lane.
use std::sync::Arc;
use std::time::Duration;

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, RebacPolicy, RecordExpiry, WorthAction,
    WorthRecord,
};
use worth_query_host::{
    Acted, CursorKey, Home, HomeConfig, ManualClock, RamDisk, RamMedia, RecordKey, Run, Timestamp,
    Value,
};

use super::fixture::{principal, text, EDITOR, HOME};

#[derive(Clone, Debug, PartialEq, WorthRecord)]
#[worth(record = "auth.ceremony", key(challenge), expiring, ttl_secs = 300)]
pub struct Ceremony {
    pub challenge: BoundedString<32>,
    pub kind: u8,
}

#[derive(WorthAction)]
#[worth(action = "auth.begin", writes(Ceremony))]
pub struct Begin {}

worth_program! {
    pub struct Auth;
    name: "auth.expiry",
    version: 1,
    entities: [],
    records: [Ceremony],
    actions: [Begin],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn expiring_record_writes_with_expiry_scans_by_prefix_and_reclaims_in_maintenance() {
    assert_eq!(
        Ceremony::RECORD.expiry(),
        RecordExpiry::Expiring {
            default_ttl_secs: Some(300)
        }
    );
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(HOME, clock.clone(), CursorKey::new([9; 32]));
    let (home, _) = Home::<Auth>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let session = home.session(principal(&home, "editor", EDITOR)).unwrap();

    // Positive compiling counterpart to `expiring_record_requires_expiry.rs`:
    // expiring records compile through `write_expiring_record`.
    let now = home.clock().unwrap();
    let soon = now
        .checked_add_whole_micros(Duration::from_secs(60))
        .unwrap();
    let later = now
        .checked_add_whole_micros(Duration::from_secs(300))
        .unwrap();
    session
        .act::<Begin, _>(Run::Fresh, session.principal(), None, |d| {
            for i in 0..8u32 {
                let challenge = format!("login:{i:02}");
                d.write_expiring_record(
                    Ceremony {
                        challenge: text(&challenge),
                        kind: 1,
                    },
                    if i < 5 { soon } else { later },
                )?;
            }
            d.write_expiring_record(
                Ceremony {
                    challenge: text("register:00"),
                    kind: 2,
                },
                later,
            )?;
            // Prefix range scan with cursor pagination inside the draft.
            let mut seen = Vec::new();
            let mut after: Option<RecordKey> = None;
            loop {
                let page = d.scan_records::<Ceremony>(b"login:", after.as_ref(), 3)?;
                for (_, row) in page.items {
                    seen.push(row.challenge.as_str().to_owned());
                }
                match page.next {
                    Some(cursor) => after = Some(cursor),
                    None => break,
                }
            }
            assert_eq!(seen.len(), 8);
            assert!(seen.iter().all(|c| c.starts_with("login:")));
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();

    // Advance past `soon`: expired rows vanish on read immediately and
    // Maintenance sweeps them in bounded batches while leaving `later` intact.
    clock.advance(Duration::from_secs(60)).unwrap();
    assert!(session
        .record::<Ceremony>(&[Value::text("login:00")])
        .unwrap()
        .is_none());
    assert!(session
        .record::<Ceremony>(&[Value::text("login:05")])
        .unwrap()
        .is_some());

    let first = home.storage().retire_expired_records(3).unwrap();
    assert_eq!(first.rows_retired, 3);
    assert!(first.more_remaining);
    let second = home.storage().retire_expired_records(10).unwrap();
    assert_eq!(second.rows_retired, 2);
    assert!(!second.more_remaining);

    // Advance past `later` and drive via `HomeWorker` Maintenance lane.
    clock.advance(Duration::from_secs(240)).unwrap();
    let mut worker = home.worker().build().unwrap();
    for _ in 0..4 {
        let _ = worker.step().unwrap();
    }
    assert_eq!(
        home.storage()
            .retire_expired_records(16)
            .unwrap()
            .rows_retired,
        0
    );
}
