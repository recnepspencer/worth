//! Seeded feature edits exercise real publication, laziness, and memo eviction.
use std::sync::Arc;

use crate::feature_refresh::family::{PartProfile, PartShape, Parts};
use crate::feature_refresh::invariant::LARGEST;
use crate::feature_refresh::{edit, Shop, Verb};

const FEATURES: u64 = 6;
const SEEDS: u64 = 256;

struct Scenario {
    links: Vec<(u64, u64)>,
    capped: Vec<(u64, u64)>,
    edit: u64,
}

impl Scenario {
    fn seeded(seed: u64) -> Self {
        let mut bits = 0x9e37_79b9_7f4a_7c15 ^ (seed + 1);
        let mut selected = || {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            bits % 3 == 0
        };
        let mut links = Vec::new();
        let mut capped = Vec::new();
        for consumer in 2..=FEATURES {
            for source in 1..consumer {
                if selected() {
                    links.push((consumer, source));
                }
            }
            if selected() {
                capped.push((consumer, 1));
            }
        }
        let edit = match seed % 4 {
            0 => LARGEST + 1,
            1 => 1,
            _ => 2 + seed % 4,
        };
        Self {
            links,
            capped,
            edit,
        }
    }

    fn expected(&self) -> (Vec<u64>, Vec<u64>) {
        let mut before = vec![1];
        let mut after = vec![if self.edit > LARGEST { 1 } else { self.edit }];
        let mut refreshed = Vec::new();
        for consumer in 2..=FEATURES {
            let mut prior = 1;
            let mut current = 1;
            let mut changed = false;
            for (_, source) in self.links.iter().filter(|(next, _)| *next == consumer) {
                let index = (*source - 1) as usize;
                prior += before[index];
                current += after[index];
                changed |= before[index] != after[index];
            }
            if self.capped.contains(&(consumer, 1)) {
                prior = 1;
                current = 1;
            }
            before.push(prior);
            after.push(current);
            if changed {
                refreshed.push(consumer);
            }
        }
        (after, refreshed)
    }
}

#[test]
fn seeded_edits_follow_changed_outputs_and_memos_evict_by_bytes() {
    for seed in 0..SEEDS {
        let scenario = Scenario::seeded(seed);
        let (shapes, refreshed) = scenario.expected();
        let shop = Shop::open(FEATURES, &scenario.links, &scenario.capped);
        let session = shop.session().with_work_ledger();
        let (result, ledger) = session.record(|session| {
            let gesture = session.workspace().begin_gesture("seeded").unwrap();
            gesture
                .run_refreshing::<Parts, _>(&[1], edit(1, Verb::SetBase(scenario.edit)))
                .map(|result| {
                    let actual = result.refreshed().to_vec();
                    shop.home
                        .branches()
                        .adopt_preview(result.into_permit().complete())
                        .unwrap();
                    actual
                })
        });
        let reads =
            ledger.reading_computes::<PartShape>() + ledger.reading_cache_hits::<PartShape>();
        if scenario.edit > LARGEST {
            assert!(result.is_err(), "seed {seed}");
            assert_eq!(reads, 0, "seed {seed}");
        } else {
            assert_eq!(result.unwrap(), refreshed, "seed {seed}");
            assert!(
                reads <= 2 * (1 + refreshed.len() as u64),
                "seed {seed}: {reads} reads"
            );
        }
        assert_eq!(shop.shapes(FEATURES), shapes, "seed {seed}");
        check_memo(&shop, seed);
    }
}

fn check_memo(shop: &Shop, seed: u64) {
    let session = shop.session();
    let answer = |profile, bytes| session.read::<PartProfile>(&1, &(profile, bytes)).unwrap();
    let size = 12_000 + (seed as usize % 257);
    let first = answer(1, size);
    let second = answer(2, size);
    assert!(Arc::ptr_eq(&first, &answer(1, size)), "seed {seed}");
    let third = answer(3, size);
    assert!(Arc::ptr_eq(&first, &answer(1, size)), "seed {seed}");
    assert!(Arc::ptr_eq(&third, &answer(3, size)), "seed {seed}");
    assert!(!Arc::ptr_eq(&second, &answer(2, size)), "seed {seed}");
    let oversized = answer(4, 64_000);
    assert!(!Arc::ptr_eq(&oversized, &answer(4, 64_000)), "seed {seed}");
}
