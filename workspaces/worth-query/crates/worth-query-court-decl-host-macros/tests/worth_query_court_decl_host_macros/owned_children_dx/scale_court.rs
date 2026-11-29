//! A keyed lookup's admitted work grows with the logarithm of its siblings.
use std::num::NonZeroUsize;

use worth_foundational::facade::{
    DeterminismContract, ExecutionBudget, ExecutionPosture, ExecutionRequestPolicy,
};

use super::program::owner;
use super::schema::{EditSketch, Verb};
use super::Desk;

const SIZES: [usize; 3] = [50, 200, 800];
const GENEROUS: u64 = 4_000_000;

fn admits(desk: &Desk, verb: &Verb, ceiling: u64) -> bool {
    let policy = ExecutionRequestPolicy::new(
        ExecutionPosture::Serial,
        DeterminismContract::CanonicalBitwise,
        ExecutionBudget::new(NonZeroUsize::MIN, None, Some(ceiling)),
    );
    desk.home
        .session(owner(&desk.home, &desk.clock))
        .with_policy(policy)
        .compute()
        .dry_run(EditSketch {
            sketch: 1,
            verb: verb.clone(),
        })
        .is_ok()
}

/// The least work ceiling that admits the whole edit. A dry run publishes
/// nothing, so every probe judges the same sketch.
fn admitted_work(desk: &Desk, verb: &Verb) -> u64 {
    let (mut refused, mut admitted) = (0, GENEROUS);
    assert!(admits(desk, verb, admitted));
    while admitted - refused > 1 {
        let ceiling = refused + (admitted - refused) / 2;
        if admits(desk, verb, ceiling) {
            admitted = ceiling;
        } else {
            refused = ceiling;
        }
    }
    admitted
}

#[test]
fn present_and_absent_lookups_stay_logarithmic_in_the_owners_children() {
    let desk = Desk::new();
    let mut filled = 0;
    let mut work = Vec::new();
    for size in SIZES {
        while filled < size {
            let next = (filled + 50).min(size);
            let keys = (filled..next).map(|index| format!("k{index:04}")).collect();
            desk.edit(
                1,
                Verb::Add {
                    keys,
                    marked: false,
                },
            )
            .unwrap();
            filled = next;
        }
        // A request may also pay a quota of earlier requests' deferred cleanup;
        // the least of several measurements is the edit alone.
        let least = |verb: &Verb| {
            (0..3)
                .map(|_| admitted_work(&desk, verb))
                .min()
                .expect("three measurements")
        };
        let lookup = |key: &str| {
            let key = key.to_owned();
            least(&Verb::Lookup { key })
        };
        // The same edit without the lookup leaves the lookup's own work.
        let stamp = least(&Verb::Stamp);
        work.push((lookup("k0007") - stamp, lookup("k0007-absent") - stamp));
    }
    for (index, sizes) in SIZES.windows(2).enumerate() {
        // Each step multiplies the siblings by four: two more comparisons. A
        // sibling scan would add at least one unit for every added child.
        let added = (sizes[1] - sizes[0]) as u64;
        let (before, after) = (work[index], work[index + 1]);
        for (before, after) in [(before.0, after.0), (before.1, after.1)] {
            assert!(
                after.saturating_sub(before) < added / 2,
                "{work:?} across {SIZES:?}"
            );
        }
    }
}
