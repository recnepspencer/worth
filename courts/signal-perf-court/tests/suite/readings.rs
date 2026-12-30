//! End-to-end commit latency with a single affected reading.
use std::sync::Arc;
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Ability, Acted, CancellationSource, CursorKey, ExecutionBudget, Grant, GrantTarget, Home,
    HomeConfig, HomeId, ManualClock, RamDisk, RamMedia, Reading, Rights, Run, ScopeKey, Timestamp,
    MAIN,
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
#[worth(producer="meter.measure", evaluation=fresh, output=i64, reads(Item::SIZE))]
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
            (0..4097)
                .map(|size| w.insert(Item { size }))
                .collect::<Result<Vec<_>, _>>()
        })
        .and_then(Acted::executed)
        .unwrap();
    let all = std::num::NonZeroU64::MAX;
    let stop = CancellationSource::new().token();
    let job = editor
        .compute_job(ExecutionBudget::bounded(all, all), stop)
        .unwrap();
    job.run(|job| {
        for &id in ids.iter().take(4096) {
            let rows = [id.id()];
            let size = Reading::for_rows(b"size", &rows);
            job.produce::<Measure>(size, |c, _| Ok(c.view(id)?.size))?;
        }
        Ok(())
    })
    .unwrap();
    let diag = home.diagnostics();
    assert_eq!(diag.reading_stats().nodes, 4096);
    let before = diag.reading_stats();
    use worth_value::{Clock, SystemClock};
    let timer = SystemClock::new();
    let timed = |id, size| {
        let start = timer.monotonic();
        editor
            .act::<Resize, _>(Run::Fresh, who, None, |w| w.set(id, Item::SIZE, size))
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
