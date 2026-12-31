//! A desk's stored values outlive the build that wrote them. A bay's
//! inspection gains a field in version 3: rows the version-2 build wrote
//! read back with the declared default after a cold reopen in a fresh
//! process, and a branch still holding the version-2 bytes diffs and merges
//! cleanly against one rewritten in version 3. The bay's calendar invite is
//! an opaque payload held exactly as the calendar sent it.

use std::sync::Arc;

use worth_query_decl::{
    Ability, BoundedString, EntityId, EntityRef, Rights, ScopeKey, Timestamp, WorthBinaryValue,
    WorthProgram,
};
use worth_query_host::{
    Acted, ChangeKind, Grant, GrantTarget, Home, HomeId, Run, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, FsMedia, HomeConfig, ManualClock, Media, RamDisk, RamMedia};

use super::desk_world::Test;

const DESK: HomeId = HomeId::from_bytes([91; 16]);
const CHILD: &str = "WORTH_WORKSHOP_CODEC_EVOLUTION_CHILD";
const BAY: &str = "WORTH_WORKSHOP_CODEC_EVOLUTION_BAY";
const INVITE: &[u8] = b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n";

/// A calendar invite exactly as the remote calendar sent it.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "workshop.ics", opaque(layout = 1, max_bytes = 4096))]
pub struct RawIcsPayload(pub Vec<u8>);

/// The desk as the version-2 build declared it.
mod earlier {
    use worth_query_decl::{
        worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy,
        WorthBinaryValue, WorthEntity,
    };
    use worth_query_host::{Draft, Error};

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "workshop.inspection", version = 2)]
    pub struct Inspection {
        pub passed: bool,
        #[worth(since = 2)]
        pub torque: u16,
    }

    #[derive(WorthEntity)]
    #[worth(name = "workshop.bay")]
    pub struct Bay {
        pub label: BoundedString<16>,
        pub inspection: Inspection,
        #[worth(weak_ref = "imported calendar references have no live targets")]
        pub invite: super::RawIcsPayload,
    }

    #[worth_query_host::action(name = "workshop.book", writes(Bay))]
    pub fn book(
        w: &mut Draft<'_, Bays, Book>,
        label: BoundedString<16>,
        inspection: Inspection,
        invite: super::RawIcsPayload,
    ) -> Result<EntityRef<Bay>, Error> {
        w.insert(Bay {
            label,
            inspection,
            invite,
        })
    }

    worth_program! {
        pub struct Bays;
        name: "workshop.bays", version: 1,

    declare: [Bay, Book],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

/// The desk as the version-3 build declares it: inspections name their
/// inspector, unknown (zero) for every inspection recorded before.
mod current {
    use worth_query_decl::{
        worth_program, BoundedString, BranchAuthorization, EntityRef, RebacPolicy,
        WorthBinaryValue, WorthEntity,
    };
    use worth_query_host::{Draft, Error};

    #[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
    #[worth(name = "workshop.inspection", version = 3)]
    pub struct Inspection {
        pub passed: bool,
        #[worth(since = 2)]
        pub torque: u16,
        #[worth(since = 3)]
        pub inspector: u32,
    }

    #[derive(WorthEntity)]
    #[worth(name = "workshop.bay")]
    pub struct Bay {
        pub label: BoundedString<16>,
        pub inspection: Inspection,
        #[worth(weak_ref = "imported calendar references have no live targets")]
        pub invite: super::RawIcsPayload,
    }

    #[worth_query_host::action(name = "workshop.book", writes(Bay))]
    pub fn book(
        w: &mut Draft<'_, Bays, Book>,
        bay: EntityRef<Bay>,
        label: Option<BoundedString<16>>,
        inspection: Option<Inspection>,
    ) -> Result<(), Error> {
        if let Some(label) = label {
            w.set(bay, Bay::LABEL, label)?;
        }
        if let Some(inspection) = inspection {
            w.set(bay, Bay::INSPECTION, inspection)?;
        }
        Ok(())
    }

    worth_program! {
        pub struct Bays;
        name: "workshop.bays", version: 1,

    declare: [Bay, Book],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

/// The version-3 desk with a query selecting bays by their inspection: a
/// byte comparison the inspection's earlier layouts would miss.
mod by_inspection {
    use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy, WorthQuery};

    use super::current::{Bay, Book, Inspection};

    #[derive(WorthQuery)]
    #[worth(name = "workshop.bays_inspected", from = Bay, ability = Read)]
    pub struct BaysInspected {
        pub inspection: Inspection,
    }

    worth_program! {
        pub struct Bays;
        name: "workshop.bays", version: 1,


    declare: [BaysInspected, Bay, Book],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(DESK, clock, CursorKey::new([6; 32]))
}

/// The foreman's session: the same key and grant labels name the same
/// principal and grants again on every reopen.
fn foreman<P: WorthProgram>(home: &Home<P>) -> Test<Session<P>> {
    let who = home.govern(|tx| tx.set_principal(b"foreman", true))?.0;
    let rows = [Ability::Read, Ability::Write];
    let branch = [
        Ability::Read,
        Ability::Write,
        Ability::Merge,
        Ability::Enter,
        Ability::Fork,
        Ability::Commit,
    ];
    for (label, rights, target) in [
        (
            "rows",
            Rights::of(&rows),
            GrantTarget::Scope(ScopeKey::DEFAULT),
        ),
        ("main", Rights::of(&branch), GrantTarget::Branch(MAIN)),
    ] {
        let id = worth_query_host::grant_named(label.as_bytes());
        home.govern(|tx| tx.grant(&Grant::allow(id, who, rights, target)))?;
    }
    Ok(home.session(who)?)
}

/// Books one bay under the version-2 build and forks `review` from it.
fn book_before_the_evolution(media: impl Media + 'static) -> Test<EntityId> {
    let home = worth_query_open::HomeBuilder::<earlier::Bays>::new(media, config())
        .open()?
        .0;
    let session = foreman(&home)?;
    let (bay, _) = session
        .act(Run::fresh(earlier::Book {
            label: BoundedString::new("bay 4")?,
            inspection: earlier::Inspection {
                passed: true,
                torque: 85,
            },
            invite: RawIcsPayload(INVITE.to_vec()),
        }))
        .and_then(Acted::executed)?;
    session.branches().create("review")?;
    worth_query_ops::OpsHome::new(&home).checkpoint()?;
    drop(session);
    home.close()?;
    Ok(bay.id())
}

fn defaulted(passed: bool, torque: u16) -> current::Inspection {
    current::Inspection {
        passed,
        torque,
        inspector: 0,
    }
}

/// Whether the version-3 build reads the bay back with the declared default.
fn reads_back_in_child(path: std::ffi::OsString, bay: &str) -> Test<bool> {
    let home = worth_query_open::HomeBuilder::<current::Bays>::new(FsMedia::open(path)?, config())
        .open()?
        .0;
    let pinned = foreman(&home)?.pin()?;
    let id = u128::from_str_radix(bay, 16)?.to_le_bytes();
    let view = pinned.view(EntityRef::<current::Bay>::new(EntityId::from_le_bytes(id))?)?;
    Ok(view.inspection == defaulted(true, 85) && view.invite == RawIcsPayload(INVITE.to_vec()))
}

#[test]
fn rows_of_the_earlier_build_read_back_with_defaults_after_a_cold_reopen_in_a_fresh_process() -> Test
{
    if let (Some(path), Ok(bay)) = (std::env::var_os(CHILD), std::env::var(BAY)) {
        // Distinct exit codes keep an unmatched libtest filter from passing.
        std::process::exit(match reads_back_in_child(path, &bay) {
            Ok(true) => 42,
            Ok(false) => 44,
            Err(_) => 45,
        });
    }
    let dir = std::env::temp_dir().join(format!("worth-workshop-codec-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    let bay = book_before_the_evolution(FsMedia::open(&dir)?)?;
    let bay = format!("{:032x}", u128::from_le_bytes(bay.to_le_bytes()));
    let status = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "suite::codec_evolution::rows_of_the_earlier_build_read_back_with_defaults_after_a_cold_reopen_in_a_fresh_process",
        ])
        .env(CHILD, &dir)
        .env(BAY, bay)
        .status()?;
    std::fs::remove_dir_all(&dir)?;
    assert_eq!(status.code(), Some(42));
    Ok(())
}

#[test]
fn a_branch_holding_the_earlier_layout_diffs_and_merges_against_the_current_one() -> Test {
    let disk = RamDisk::new();
    let bay = book_before_the_evolution(RamMedia::new(&disk))?;
    let home = worth_query_open::HomeBuilder::<current::Bays>::new(RamMedia::new(&disk), config())
        .open()?
        .0;
    let session = foreman(&home)?;
    let bay = EntityRef::<current::Bay>::new(bay)?;
    let review = session.branches().lookup("review")?;
    // On review the stored inspection stays as version 2 wrote it; on main
    // it is rewritten in version 3.
    session.branches().switch(review)?;
    let east = BoundedString::new("bay 4 east")?;
    session
        .act(Run::fresh(current::Book {
            bay,
            label: Some(east),
            inspection: None,
        }))
        .and_then(Acted::executed)?;
    let reviewed = session.pin()?;
    assert_eq!(reviewed.view(bay)?.inspection, defaulted(true, 85));
    session.branches().switch(MAIN)?;
    let signed = current::Inspection {
        inspector: 9,
        ..defaulted(true, 85)
    };
    session
        .act(Run::fresh(current::Book {
            bay,
            label: None,
            inspection: Some(signed.clone()),
        }))
        .and_then(Acted::executed)?;
    use worth_query_host::ReviewTarget;
    use worth_query_ops::OpsReadExt;
    let main = session.pin()?;
    let changed = reviewed.diff_from(&main)?;
    // Review changed the label and still holds the version-2 inspection;
    // main signed the inspection in version 3.
    let [change] = changed.as_slice() else {
        return Err(format!("expected one changed row, found {}", changed.len()).into());
    };
    assert_eq!(change.entity, bay.id());
    assert!(matches!(&change.kind, ChangeKind::Updated { fields } if fields.len() == 2));
    let preview = session.branches().review(ReviewTarget::Merge(review))?;
    assert!(preview.conflicts().is_empty());
    session.branches().merge_branch(review, None, None)?;
    let merged = session.pin()?.view(bay)?;
    assert_eq!(merged.label.as_str(), "bay 4 east");
    assert_eq!(merged.inspection, signed);
    assert_eq!(merged.invite, RawIcsPayload(INVITE.to_vec()));
    Ok(())
}

#[test]
fn an_earlier_inspection_is_compared_by_value_never_by_its_stored_bytes() -> Test {
    let dir = std::env::temp_dir().join(format!("worth-workshop-compare-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    let bay = book_before_the_evolution(FsMedia::open(&dir)?)?;
    // The stored bytes are version 2's, so a query by value would miss the
    // bay: the program declaring it does not open.
    let refused = match worth_query_open::HomeBuilder::<by_inspection::Bays>::new(
        FsMedia::open(&dir)?,
        config(),
    )
    .open()
    {
        Ok(_) => return Err("a query comparing an evolving field opened".into()),
        Err(error) => error.to_string(),
    };
    assert!(refused.contains("evolving type"), "{refused}");
    // Read cold and compared as values, the earlier inspection is found.
    let home = worth_query_open::HomeBuilder::<current::Bays>::new(FsMedia::open(&dir)?, config())
        .open()?
        .0;
    let view = foreman(&home)?
        .pin()?
        .view(EntityRef::<current::Bay>::new(bay)?)?;
    assert_eq!(view.inspection, defaulted(true, 85));
    drop(home);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}
