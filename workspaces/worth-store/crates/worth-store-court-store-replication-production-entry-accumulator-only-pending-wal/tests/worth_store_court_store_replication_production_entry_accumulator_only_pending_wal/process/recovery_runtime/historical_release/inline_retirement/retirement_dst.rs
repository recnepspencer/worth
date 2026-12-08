use super::super::*;
use std::io::Write as _;
use worth_store::physical_runtime::{
    PhysicalReclaimBudget, PhysicalReclaimPassEnd as End, PhysicalRetirementDenial,
};

mod retirement_itf;

const ONE_PAGE: u64 = 16 * 1024;
const PASS: PhysicalReclaimBudget = PhysicalReclaimBudget::new(64, 64 * ONE_PAGE);

#[derive(Clone, Copy)]
enum Cut {
    IntentDurable,
    UnlinkVolatile,
    UnlinkDurable,
}

impl Cut {
    fn at_seed(seed: u64) -> Self {
        match seed % 3 {
            0 => Self::IntentDurable,
            1 => Self::UnlinkVolatile,
            _ => Self::UnlinkDurable,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::IntentDurable => "intent-durable",
            Self::UnlinkVolatile => "unlink-volatile",
            Self::UnlinkDurable => "unlink-durable",
        }
    }

    fn interrupt(
        self,
        serving: &ServingPhysicalRuntime,
    ) -> worth_store::physical_runtime::PhysicalReclaimPass {
        match self {
            Self::IntentDurable => serving.certification_stop_before_retirement_delete(),
            Self::UnlinkVolatile => return fail_segment_directory_sync(serving),
            Self::UnlinkDurable => serving.certification_stop_after_retirement_delete(),
        }
        serving.reclaim_within_budget(PASS)
    }
}

#[test]
fn superseded_inline_generations_settle_after_power_loss_cuts_and_cold_reopen() {
    let seeds = std::env::var("WORTH_STORE_RETIREMENT_SEEDS").map_or(256, |text| {
        text.parse::<u64>().expect("retirement seed count")
    });
    assert!(seeds >= 256);
    let offset = std::env::var("WORTH_STORE_RETIREMENT_SEED_OFFSET").map_or(0, |text| {
        text.parse::<u64>().expect("retirement seed offset")
    });
    let end = offset.checked_add(seeds).expect("retirement seed range");
    let retired = (offset..end).map(run_seed).sum::<usize>();
    assert!(retired > seeds as usize * 4);
}

fn run_seed(seed: u64) -> usize {
    if seed % 64 == 0 {
        let pages = [5, 12, 26, 32][((seed / 64) % 4) as usize];
        super::super::sealed_generation_sizes::exercise_size(pages);
    }
    let world = PhysicalResidencyStoreWorld::initialize_for_recovery("inline-retirement-cut")
        .expect("store");
    let serving = world.serving();
    let placement = world.placement();
    let anchor = name(CHECKPOINT);
    let mut last = empty_generation_beside_released_tail_slot(serving, placement);
    assert!(!last.is_empty());
    for generation in 3..8 {
        last = value(
            (seed ^ generation) as u8,
            256 + (seed.rotate_left(7) % 701) as usize,
        );
        publish(serving, placement, anchor, generation, last.clone()).unwrap();
    }
    let published = inline_generation_files(world.root());
    let repacked = repack(serving, placement);
    assert!(
        repacked.repacked_generations > 0,
        "seed {seed}: {repacked:?}"
    );
    assert_ne!(repacked.end, PhysicalSealedPageRepackPassEnd::Refused);

    let root = world.retained_root();
    let segment_dir = root.path().join("families/records/segments");
    let before = inline_generation_files(root.path());
    assert!(before.len() >= 6, "seed {seed}: {before:?}");
    let first = before.first().unwrap();
    assert!(
        published.contains(first),
        "seed {seed}: repack created the source file"
    );
    let source = segment_dir.join(first);
    let saved = std::fs::read(&source).unwrap();
    assert_eq!(saved.len() as u64, ONE_PAGE);

    let cut = Cut::at_seed(seed);
    let interrupted = cut.interrupt(serving);
    assert_eq!(
        interrupted.end,
        End::Denied(PhysicalRetirementDenial::Delete),
        "seed {seed}"
    );
    assert_eq!(interrupted.retired_artifacts, 0, "seed {seed}");
    let after = inline_generation_files(root.path());
    let removed = before.difference(&after).collect::<Vec<_>>();
    match cut {
        Cut::IntentDurable => assert!(removed.is_empty(), "seed {seed}"),
        Cut::UnlinkVolatile | Cut::UnlinkDurable => assert_eq!(removed, [first], "seed {seed}"),
    }
    drop(world);

    // Model power loss at the directory synchronization boundary by
    // restoring the exact file whose unlink returned without that barrier.
    if matches!(cut, Cut::UnlinkVolatile) {
        let mut restored = std::fs::File::create_new(&source).unwrap();
        restored.write_all(&saved).unwrap();
        restored.sync_all().unwrap();
    }

    let reopened = serve(root.path(), "inline retirement crash recovery");
    let reopened_visible = source.exists();
    let pass = reopened.reclaim_within_budget(PASS);
    assert_eq!(pass.end, End::Drained, "seed {seed}: {pass:?}");
    assert_eq!(current(&reopened, anchor), Some((8, last)), "seed {seed}");
    let final_files = inline_generation_files(root.path());
    assert_eq!(final_files.len(), 1, "seed {seed}: {final_files:?}");
    assert!(!final_files.contains(first), "seed {seed}");
    let second = reopened.reclaim_within_budget(PASS);
    assert_eq!((second.retired_artifacts, second.end), (0, End::Drained));
    retirement_itf::emit(
        seed,
        [
            ("published", published.contains(first)),
            ("repacked", before.contains(first)),
            (cut.name(), after.contains(first)),
            ("reopened", reopened_visible),
            ("settled", final_files.contains(first)),
        ],
    );
    reopened.close();
    before.len() - final_files.len()
}

fn fail_segment_directory_sync(
    serving: &ServingPhysicalRuntime,
) -> worth_store::physical_runtime::PhysicalReclaimPass {
    serving.certification_pause_before_retirement_intent();
    std::thread::scope(|scope| {
        let retirement = scope.spawn(|| serving.reclaim_within_budget(PASS));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !serving.certification_retirement_intent_arrived()
            && !retirement.is_finished()
            && std::time::Instant::now() < deadline
        {
            std::thread::yield_now();
        }
        let arrived = serving.certification_retirement_intent_arrived();
        serving.certification_fail_next_removal_directory_sync();
        serving.certification_release_retirement_intent();
        let interrupted = retirement.join().unwrap();
        assert!(
            arrived,
            "retirement failed to reach its WAL intent: {interrupted:?}"
        );
        interrupted
    })
}
