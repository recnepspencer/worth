//! End-to-end commit latency with a single affected reading.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, RebacPolicy, Rights, ScopeKey, Timestamp,
    WorthAction, WorthEntity,
};
use worth_query_host::{
    Acted, ExecutionBudget, Grant, GrantTarget, HomeId, Run, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::{CancellationSource, PinnedSnapshotOpsExt};

#[derive(WorthEntity)]
#[worth(name = "meter.item")]
pub struct Item {
    pub size: i64,
}
#[derive(WorthAction)]
#[worth(name = "meter.resize", writes(Item))]
pub struct Resize {}
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name="meter.measure", question=worth_query_decl::EntityRef<Item>, output=i64, reads(Item::SIZE), memo = none)]
pub struct Measure;
worth_program! {
 pub struct Meter;
 name:"meter",

    declare: [Item, Resize, Measure],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn marking_one_of_4096_readings() {
    let _alone = crate::alone();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1000)));
    let config = HomeConfig::new(HomeId::from_bytes([42; 16]), clock, CursorKey::new([1; 32]));
    let (home, _) = HomeBuilder::<Meter>::new(RamMedia::new(&RamDisk::new()), config)
        .bind_recipe::<Measure>(|c, id| Ok(c.view(*id)?.size))
        .open()
        .unwrap();
    let who = home
        .govern(|tx| tx.set_principal(b"editor", true))
        .unwrap()
        .0;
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
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(label.as_bytes()),
                who,
                rights,
                target,
            ))
        })
        .unwrap();
    }
    let editor = home.session(who).unwrap();
    let (ids, _) = editor
        .act(Run::fresh(who, Resize {}), |w, _| {
            (0..4097)
                .map(|size| w.insert(Item { size }))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let all = std::num::NonZeroU64::MAX;
    let stop = CancellationSource::new().token();
    let pin = editor.pin().unwrap();
    let job = pin
        .compute_job(ExecutionBudget::bounded(all, all), stop)
        .unwrap();
    job.run(|job| {
        for &id in ids.iter().take(4096) {
            job.ask::<Measure>(&id)?;
        }
        Ok(())
    })
    .unwrap();
    let diag = worth_query_ops::OpsHome::new(&home).diagnostics();
    assert_eq!(diag.reading_stats().nodes, 4096);
    let before = diag.reading_stats();
    use worth_value::{Clock, SystemClock};
    let timer = SystemClock::new();
    let timed = |id, size| {
        let start = timer.monotonic();
        editor
            .act(Run::fresh(who, Resize {}), |w, _| {
                w.set(id, Item::SIZE, size)
            })
            .and_then(Acted::executed)
            .unwrap();
        timer.monotonic().saturating_duration_since(start)
    };
    // Alternate order so warming and drift affect both rows. Each commit
    // changes one field, and only the first row has a reader.
    let mut differences = Vec::new();
    let mut elapsed = std::time::Duration::ZERO;
    for size in 1..=501 {
        let (hit, miss) = if size % 2 == 0 {
            (timed(ids[0], size), timed(ids[4096], size))
        } else {
            let miss = timed(ids[4096], size);
            (timed(ids[0], size), miss)
        };
        elapsed += hit;
        differences.push(
            i128::try_from(hit.as_nanos()).unwrap() - i128::try_from(miss.as_nanos()).unwrap(),
        );
    }
    differences.sort_unstable();
    let after = diag.reading_stats();
    assert_eq!(after.marked - before.marked, 501);
    assert_eq!(after.compared, before.compared);
    eprintln!("4096 resident readings, one marked per matched commit, mean commit including marking {:?}, median paired difference {} ns over 501 pairs",elapsed/501,differences[250]);
}
