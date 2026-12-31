//! S8 non-interference across the spill threshold. Twin homes differ only
//! in a quote's sensitive cost: 64 B kept in its row, or 25.8 MiB kept
//! outside it, with every blob chunk of the long one then corrupted. A
//! reader refused the cost runs view, stamp, query, live, why_changed and
//! a merge preview whose two sides tie on the cost at equal stamps, and
//! is refused a write of it; both homes answer it alike, refuse it alike,
//! wake it alike and move the same media for it, and the engineer's
//! rename beside the corrupted cost commits in both.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use worth_query_decl::{EntityId, EntityRef};
use worth_query_host::{
    BranchId, Frame, Home, Pace, QueryPage, ReviewTarget, RowDelta, SnapshotRead, MAIN,
};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::{LiveStats, OpsConflictReviewExt, OpsLiveExt};

use super::program::{
    corrupt_blobs, open, principal, run_action, text, InsertQuote, Parts, Quote, Quotes,
    SetQuoteCost, SetQuoteName, ENGINEER, READER, WRAP_CUT,
};

/// Everything the refused reader observes, and what observing it moved.
#[derive(Debug, PartialEq)]
struct Observed {
    answers: Vec<String>,
    wakes: u64,
    stats: LiveStats,
    reads: u64,
}

/// The twin whose quote costs `len` bytes on each side of a fork, read
/// cold by a reader refused the cost; and whether the owner can still
/// read the cost after its blob chunks were corrupted.
fn twin(len: usize) -> (Observed, u64, bool) {
    let disk = RamDisk::new();
    let home = open(RamMedia::new(&disk));
    let engineer = principal(&home, "engineer", ENGINEER);
    let reader = principal(&home, "reader", READER);
    let session = home.session(engineer).unwrap();
    let quote = run_action(
        &session,
        InsertQuote {
            name: text("wrap cut"),
            fill: 0xC0,
            len: len as u32,
        },
    )
    .unwrap();
    // One write of the cost on each side: an equal-stamp tie.
    let branches = session.branches();
    let fork = branches.create("supplier").unwrap();
    branches.switch(fork).unwrap();
    run_action(
        &session,
        SetQuoteCost {
            quote,
            fill: 0xC1,
            len: len as u32,
        },
    )
    .unwrap();
    branches.switch(MAIN).unwrap();
    run_action(
        &session,
        SetQuoteCost {
            quote,
            fill: 0xC2,
            len: len as u32,
        },
    )
    .unwrap();
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let corrupted = corrupt_blobs(&disk);
    assert_eq!(corrupted > 0, len > 1 << 14, "{corrupted} chunks corrupted");

    let home = open(RamMedia::new(&disk));
    let before = worth_query_ops::OpsHome::new(&home).media_counters();
    let observed = refused(&home, (engineer, reader), quote, fork);
    let moved = worth_query_ops::OpsHome::new(&home)
        .media_counters()
        .since(&before);
    let pin = home.session(engineer).unwrap().pin().unwrap();
    let owner = pin.view(quote).map(|seen| seen.cost.present().is_some());
    let observed = Observed {
        reads: moved.reads,
        ..observed
    };
    (observed, moved.read_bytes, owner.unwrap_or(false))
}

/// What `reader` observes of `quote`, while `engineer` renames it once.
fn refused(
    home: &Home<Parts>,
    (engineer, reader): (EntityId, EntityId),
    quote: EntityRef<Quote>,
    fork: BranchId,
) -> Observed {
    let session = home.session(reader).unwrap();
    let pin = session.pin().unwrap();
    let seen = pin.view(quote).unwrap();
    let mut answers = vec![
        format!("{:?} {:?}", seen.name, seen.cost),
        format!("{:?}", pin.stamp(quote)),
        // Refused: the reader may not write the cost it may not read.
        format!(
            "{:?}",
            run_action(
                &session,
                SetQuoteCost {
                    quote,
                    fill: 1,
                    len: 1,
                },
            )
        ),
        format!("{:?}", pin.query(Quotes).unwrap().rows()),
    ];
    // Revisions name their commits, whose ids hash what the reader is
    // refused; everything else of them is compared.
    use worth_query_ops::PinnedSnapshotOpsExt;
    let revisions = pin.why_changed(quote, Quote::COST, 8);
    answers.push(format!(
        "{:?}",
        revisions.map(|revisions| {
            (revisions.into_iter())
                .map(|r| (r.kind, r.after, r.at, r.summary, r.actor, r.merge_decision))
                .collect::<Vec<_>>()
        })
    ));
    let review = session
        .branches()
        .review(ReviewTarget::Merge(fork))
        .unwrap();
    answers.push(format!(
        "{:?} {} {} {:?}",
        review.conflicts(),
        review.fast_forward(),
        review.up_to_date(),
        review.readiness(),
    ));
    drop(pin);

    let mut live = session.live(Quotes, Pace::immediate()).unwrap();
    let wakes = Arc::new(AtomicU64::new(0));
    let count = wakes.clone();
    live.on_dirty(move || {
        count.fetch_add(1, Ordering::SeqCst);
    })
    .unwrap();
    let frame = |frame: Frame<QueryPage<Quote>, Vec<RowDelta<Quote>>>| match frame {
        Frame::Reset(page) => format!("reset {:?}", page.rows()),
        Frame::Delta(deltas) => format!("delta {deltas:?}"),
        Frame::Pending { until } => format!("pending {until:?}"),
        Frame::Quiet => "quiet".to_owned(),
    };
    answers.push(frame(live.poll().unwrap()));
    // Renaming beside the corrupted cost reads none of its blob.
    let owner = home.session(engineer).unwrap();
    run_action(
        &owner,
        SetQuoteName {
            quote,
            name: text("wrap cut b"),
        },
    )
    .unwrap();
    answers.push(frame(live.poll().unwrap()));
    Observed {
        answers,
        wakes: wakes.load(Ordering::SeqCst),
        stats: live.stats(),
        reads: 0,
    }
}

#[test]
fn a_reader_refused_a_cost_sees_alike_whether_it_spilled_and_opens_no_blob() {
    let (short, short_bytes, short_owner) = twin(64);
    let (long, long_bytes, long_owner) = twin(WRAP_CUT);
    assert_eq!(short, long);
    // The row's page holds the cost's reference in place of its 64 bytes;
    // one blob object record of the cost's 394 chunks alone is 12 KiB.
    assert!(
        long_bytes.abs_diff(short_bytes) < 256,
        "{short_bytes} {long_bytes}"
    );
    assert!(short.wakes > 0 && short.stats.evaluations > 0, "{short:?}");
    assert!(short_owner, "the short cost lives in its row");
    assert!(!long_owner, "the corrupted chunks are the cost's own");
}
