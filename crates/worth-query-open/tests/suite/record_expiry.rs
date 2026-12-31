//! Declared expiring home records require explicit expiry via
//! `Draft::write_expiring_record`, enumerate via native ordered prefix range
//! scans (`Draft::scan_records` / `HomeRecords::scan_prefix`), hide expired
//! rows at read time, and reclaim expired rows in bounded batches through the
//! Maintenance lane.
use std::sync::Arc;
use std::time::Duration;
use worth_query_ops::OpsDraftAdvancedExt;
use worth_query_ops::OpsSessionExt;

use worth_query_decl::lowering::WorthRecord;
use worth_query_decl::{
    lowering::RecordExpiry, worth_program, Ability, BoundedString, BranchAuthorization, Principal,
    RebacPolicy, Rights, ScopeKey, Timestamp, WorthAction, WorthEntity, WorthRecord,
};
use worth_query_host::{Acted, Grant, GrantTarget, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::RecordKey;

use super::fixture::{principal, text, EDITOR, HOME};

#[derive(Clone, Debug, PartialEq, WorthEntity)]
#[worth(name = "auth.item")]
pub struct Item {
    pub title: BoundedString<32>,
}

#[derive(Clone, Debug, PartialEq, WorthRecord)]
#[worth(name = "auth.item_note", key(item))]
pub struct ItemNote {
    pub item: Principal,
    pub note: BoundedString<32>,
}

#[derive(Clone, Debug, PartialEq, WorthRecord)]
#[worth(name = "auth.ceremony", key(challenge), expiring, ttl_secs = 300)]
pub struct Ceremony {
    pub challenge: BoundedString<32>,
    pub kind: u8,
}

#[derive(WorthAction)]
#[worth(name = "auth.begin", writes(Ceremony, Item, ItemNote))]
pub struct Begin {}

worth_program! {
    pub struct Auth;
    name: "auth.expiry",
    version: 1,



    declare: [Item, Begin, Ceremony, ItemNote],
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
    let (home, _) =
        worth_query_open::HomeBuilder::<Auth>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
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
        .act(Run::fresh(session.principal(), Begin {}), |d, _| {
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
                let page = d.scan_records::<Ceremony>(b"login:", after.as_ref(), 3, None)?;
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
        .record::<Ceremony>(&worth_query_decl::BoundedString::new("login:00").unwrap())
        .unwrap()
        .is_none());
    assert!(session
        .record::<Ceremony>(&worth_query_decl::BoundedString::new("login:05").unwrap())
        .unwrap()
        .is_some());

    let first = worth_query_ops::OpsHome::new(&home)
        .retire_expired_records(3)
        .unwrap();
    assert_eq!(first.rows_retired, 3);
    assert!(first.more_remaining);
    let second = worth_query_ops::OpsHome::new(&home)
        .retire_expired_records(10)
        .unwrap();
    assert_eq!(second.rows_retired, 2);
    assert!(!second.more_remaining);

    // Advance past `later` and drive via `HomeWorker` Maintenance lane.
    clock.advance(Duration::from_secs(240)).unwrap();
    let mut worker = worth_query_ops::HomeWorkerBuilder::new(&home)
        .build()
        .unwrap();
    for _ in 0..4 {
        let _ = worker.step().unwrap();
    }
    assert_eq!(
        worth_query_ops::OpsHome::new(&home)
            .retire_expired_records(16)
            .unwrap()
            .rows_retired,
        0
    );
}

#[test]
fn prefix_scan_hides_records_keyed_by_unreadable_entities_and_never_leaks_cursor() {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(HOME, clock, CursorKey::new([11; 32]));
    let (home, _) =
        worth_query_open::HomeBuilder::<Auth>::new(RamMedia::new(&RamDisk::new()), config)
            .open()
            .unwrap();
    let public = ScopeKey::named("public");
    let secret = ScopeKey::named("secret");
    let admin = home
        .govern(|tx| tx.set_principal(b"admin", true))
        .unwrap()
        .0;
    let reader = home
        .govern(|tx| tx.set_principal(b"reader", true))
        .unwrap()
        .0;
    for (id, who, rights, target) in [
        (
            b"admin-main".as_slice(),
            admin,
            Rights::of(&[
                Ability::Enter,
                Ability::Read,
                Ability::Write,
                Ability::Commit,
            ]),
            GrantTarget::Branch(MAIN),
        ),
        (
            b"admin-pub",
            admin,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(public),
        ),
        (
            b"admin-sec",
            admin,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(secret),
        ),
        (
            b"reader-main",
            reader,
            Rights::of(&[
                Ability::Enter,
                Ability::Read,
                Ability::Write,
                Ability::Commit,
            ]),
            GrantTarget::Branch(MAIN),
        ),
        (
            b"reader-pub",
            reader,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(public),
        ),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(id),
                who,
                rights,
                target,
            ))
        })
        .unwrap();
    }

    let admin_session = home.session(admin).unwrap();
    let (pub_item, sec_item) = admin_session
        .act(Run::fresh(admin, Begin {}), |d, _| {
            d.in_scope(public);
            let p = d.insert(Item {
                title: text("public"),
            })?;
            d.put_record(ItemNote {
                item: Principal::new(p.id()),
                note: text("visible-note"),
            })?;
            d.in_scope(secret);
            let s = d.insert(Item {
                title: text("secret"),
            })?;
            d.put_record(ItemNote {
                item: Principal::new(s.id()),
                note: text("hidden-note"),
            })?;
            Ok((Principal::new(p.id()), Principal::new(s.id())))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;

    // Reader with access ONLY to `public` sees ONLY `pub_item`'s note,
    // and receives `next == None` even with `limit == 1` (never leaking
    // the existence of the hidden `sec_item` note via a trailing cursor).
    let reader_session = home.session(reader).unwrap();
    let (seen, next) = reader_session
        .act(Run::fresh(reader, Begin {}), |d, _| {
            let page = d.scan_records::<ItemNote>(b"", None, 1, None)?;
            let notes: Vec<_> = page
                .items
                .into_iter()
                .map(|(_, row)| (row.item, row.note.as_str().to_owned()))
                .collect();
            Ok((notes, page.next.is_some()))
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    assert_eq!(seen, vec![(pub_item, "visible-note".to_owned())]);
    assert!(
        !next,
        "prefix scan must not emit a trailing cursor disclosing hidden entity records"
    );

    // Admin sees both records across paginated prefix scan.
    let all = admin_session
        .act(Run::fresh(admin, Begin {}), |d, _| {
            let mut out = Vec::new();
            let mut after = None;
            loop {
                let page = d.scan_records::<ItemNote>(b"", after.as_ref(), 1, None)?;
                for (_, row) in page.items {
                    out.push(row.item);
                }
                match page.next {
                    Some(c) => after = Some(c),
                    None => break,
                }
            }
            Ok(out)
        })
        .and_then(Acted::executed)
        .unwrap()
        .0;
    assert_eq!(all.len(), 2);
    assert!(all.contains(&pub_item) && all.contains(&sec_item));
}

mod expiry_delivery;
