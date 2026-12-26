//! End-to-end commit latency with a single affected reading.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, CursorKey, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, RamDisk,
    RamMedia, Reading, Rights, Run, ScopeKey, Timestamp, MAIN,
};

#[derive(WorthSchema)]
#[worth(entity = "meter.item")]
pub struct Item {
    pub size: i64,
}
#[derive(WorthAction)]
#[worth(action = "meter.resize", writes(Item))]
pub struct Resize {}
#[derive(WorthProducer)]
#[worth(producer="meter.measure",evaluation=fresh,output=i64,reads(Item))]
pub struct Measure;
worth_program! {
 pub struct Meter;
 name:"meter",entities:[Item],actions:[Resize],producers:[Measure],
 authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn marking_one_of_4096_readings() {
    let _alone = crate::alone();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1000)));
    let config = HomeConfig::new(HomeId::from_bytes([42; 16]), clock, CursorKey::new([1; 32]));
    let (home, _) = Home::<Meter>::open(RamMedia::new(&RamDisk::new()), config).unwrap();
    let gov = home.governance();
    let who = gov.register_principal(b"editor").unwrap();
    for (label, target, rights) in [
        (
            "rows",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            Rights::of(&[Ability::Read, Ability::Write]),
        ),
        (
            "branch",
            GrantTarget::Branch(MAIN),
            Rights::of(&[
                Ability::Enter,
                Ability::Read,
                Ability::Commit,
                Ability::Write,
            ]),
        ),
    ] {
        gov.grant(&Grant::allow(
            gov.grant_id(label.as_bytes()),
            who,
            rights,
            target,
        ))
        .unwrap();
    }
    let editor = home.session(who).unwrap();
    let (ids, _) = editor
        .act::<Resize, _>(Run::Fresh, who, None, |w| {
            (0..4096)
                .map(|size| w.insert(Item { size }))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let pin = editor.pin().unwrap();
    for &id in &ids {
        pin.produce::<Measure>(Reading::for_rows(b"size", &[id.id()]), |c| {
            Ok(c.view(id)?.size)
        })
        .unwrap();
    }
    let diag = home.diagnostics();
    assert_eq!(diag.reading_stats().nodes, 4096);
    let before = diag.reading_stats();
    use worth_value::{Clock, SystemClock};
    let timer = SystemClock::new();
    let start = timer.monotonic();
    for size in 1..=100 {
        editor
            .act::<Resize, _>(Run::Fresh, who, None, |w| w.set(ids[0], Item::SIZE, size))
            .and_then(Acted::executed)
            .unwrap();
    }
    let elapsed = timer.monotonic().saturating_duration_since(start) / 100;
    let after = diag.reading_stats();
    assert_eq!(after.marked - before.marked, 100);
    assert_eq!(after.compared, before.compared);
    eprintln!(
        "4096 resident readings, one marked per commit, mean commit including marking {elapsed:?}"
    );
}
