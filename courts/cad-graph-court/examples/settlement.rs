//! Run with cargo run --release -p cad-graph-court --example settlement.
//! Measure the first memo probe on each large preview separately from
//! settlement, publication and cold replay. No latency threshold.
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{
    worth_program, Ability, Answer, BranchAuthorization, EntityRef, RebacPolicy, Rights, ScopeKey,
    Timestamp, WorthEntity, WorthProducer,
};
use worth_query_host::{
    Draft, Error, ExecutionBudget, Grant, GrantTarget, HomeId, PreparedPreview, SnapshotRead, MAIN,
};
use worth_query_open::{
    CursorKey, ExecutionRequestPolicy, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia,
};
use worth_query_ops::{CancellationSource, OpsHome, OpsPreviewExt, PinnedSnapshotOpsExt};
use worth_value::{Clock, SystemClock};

#[derive(WorthEntity)]
#[worth(name = "assembly.part")]
pub struct Part {
    pub number: u64,
    pub width: u64,
    pub height: u64,
    pub depth: u64,
}

#[derive(WorthProducer)]
#[worth(name = "assembly.mesh", subject = Part, output = Vec<u8>,
    reads(Part::NUMBER, Part::WIDTH, Part::HEIGHT, Part::DEPTH))]
pub struct Mesh;

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "assembly.size", question = EntityRef<Part>, output = u64, reads(Part::WIDTH))]
pub struct Size;

#[worth_query_host::action(name = "assembly.add_one", writes(Part))]
pub fn add_one(d: &mut Draft<'_, Assembly, AddOne>, number: u64) -> Result<EntityRef<Part>, Error> {
    d.insert(part(number))
}

#[worth_query_host::action(name = "assembly.add_batch", writes(Part))]
pub fn add_batch(
    d: &mut Draft<'_, Assembly, AddBatch>,
    start: u64,
    count: u64,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Part>, 65536>, Error> {
    let rows = (|| -> Result<Vec<EntityRef<Part>>, Error> {
        (1..=count).map(|i| d.insert(part(start + i))).collect()
    })()?;
    Ok(worth_query_decl::BoundedVec::new(rows)?)
}

worth_program! {
    pub struct Assembly;
    name: "assembly.program",


    declare: [Part, Mesh, AddOne, AddBatch, Size],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn part(number: u64) -> Part {
    Part {
        number,
        width: 17,
        height: 23,
        depth: 11,
    }
}

fn main() {
    const ROWS: u64 = 3000;
    let disk = RamDisk::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let sizes = Arc::new(AtomicUsize::new(0));
    let open = || {
        let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(42)));
        let config = HomeConfig::new(HomeId::from_bytes([1; 16]), clock, CursorKey::new([7; 32]))
            .workers(ExecutionRequestPolicy::Automatic(4.try_into().unwrap()));
        let count = calls.clone();
        let probes = sizes.clone();
        HomeBuilder::<Assembly>::new(RamMedia::new(&disk), config)
            .bind_recipe::<Size>(move |r, seed| {
                probes.fetch_add(1, Ordering::Relaxed);
                Ok(r.view(*seed)?.width)
            })
            .bind_producer::<Mesh>(move |r, id| {
                count.fetch_add(1, Ordering::Relaxed);
                let n = r.read_field(id, Part::NUMBER)?;
                let size = r.read_field(id, Part::WIDTH)?
                    * r.read_field(id, Part::HEIGHT)?
                    * r.read_field(id, Part::DEPTH)?;
                // A mix of inline answers and distinct spilled blobs.
                let mut bytes = (size + n).to_le_bytes().to_vec();
                if n.is_multiple_of(10) {
                    bytes.resize(20 << 10, 1);
                }
                Ok(bytes)
            })
            .open()
            .unwrap()
            .0
    };
    let home = open();
    let who = home
        .govern(|tx| tx.set_principal(b"builder", true))
        .unwrap()
        .0;
    for (label, target, rights) in [
        (
            "branch",
            GrantTarget::Branch(MAIN),
            Rights::of(&[Ability::Enter, Ability::Commit]),
        ),
        (
            "scope",
            GrantTarget::Scope(ScopeKey::DEFAULT),
            Rights::of(&[Ability::Read, Ability::Write]),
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
    let session = home.session(who).unwrap();
    let seed = session.act(AddOne { number: 0 }).unwrap();
    let budget = ExecutionBudget::bounded(NonZeroU64::MAX, NonZeroU64::MAX);
    let (initial, _) = session
        .pin()
        .unwrap()
        .compute_job(budget, CancellationSource::new().token())
        .unwrap()
        .run(|job| {
            OpsHome::new(&home)
                .memo_writer()
                .persist_answer::<Size>(job, &seed)
        })
        .unwrap();
    assert_eq!(initial, Answer::Answered(17));
    assert_eq!(sizes.load(Ordering::Relaxed), 1);
    let timer = SystemClock::new();
    let mut settle = 0;
    let mut preview = 0;
    let mut publish = 0;
    let mut parts = Vec::new();
    for batch in 0..3 {
        let start = timer.monotonic();
        let ((settled, inspected), staged) = session
            .prepare_preview(
                &session
                    .plan(AddBatch {
                        start: batch * ROWS,
                        count: ROWS,
                    })
                    .unwrap(),
                None,
                |_, snapshot| {
                    let settled = timer.monotonic().saturating_duration_since(start);
                    let size = snapshot.with_job(|job| job.ask::<Size>(&seed))?;
                    assert_eq!(size, Answer::Answered(17));
                    assert_eq!(sizes.load(Ordering::Relaxed), 1, "unchanged seed");
                    Ok((
                        settled,
                        timer.monotonic().saturating_duration_since(start) - settled,
                    ))
                },
            )
            .and_then(PreparedPreview::settled)
            .unwrap();
        settle += settled.as_micros();
        preview += inspected.as_micros();
        let start = timer.monotonic();
        let added = session.publish_preview(staged).unwrap();
        publish += timer
            .monotonic()
            .saturating_duration_since(start)
            .as_micros();
        parts.extend(added);
    }
    let head = session.pin().unwrap().commit();
    drop(session);
    drop(home);
    disk.crash();
    calls.store(0, Ordering::Relaxed);
    let start = timer.monotonic();
    let recovered = open();
    let reopen = timer
        .monotonic()
        .saturating_duration_since(start)
        .as_micros();
    let start = timer.monotonic();
    let pin = recovered.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.commit(), head);
    for (n, id) in (1u64..).zip(parts) {
        let bytes = pin.output::<Mesh>(id).unwrap().unwrap();
        assert_eq!(bytes[..8], (n + 17 * 23 * 11).to_le_bytes());
        assert_eq!(bytes.len(), if n.is_multiple_of(10) { 20 << 10 } else { 8 });
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let inspect = timer
        .monotonic()
        .saturating_duration_since(start)
        .as_micros();
    println!("microseconds settle={settle} preview={preview} publish={publish} reopen={reopen} inspect={inspect}");
}
