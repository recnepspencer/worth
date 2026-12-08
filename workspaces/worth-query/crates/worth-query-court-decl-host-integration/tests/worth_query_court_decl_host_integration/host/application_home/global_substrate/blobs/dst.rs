//! Seeded traces against the staging, attachment and protection transitions
//! in specs/quint/blob_staging_gc/BlobStagingGc.qnt.
use super::{stage, AttachAsset, SettingRow, World, OWNER};
use crate::host::application_home::global_substrate::{cross_branch, world::KEYS};
use std::{io::Read, sync::Arc, time::Duration};
use worth_dst::Seed;
use worth_execution::time::{ControlledTime, TimeSampler};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock, branches::BranchName,
};

struct Model {
    retained_branches: usize,
    snapshot: bool,
    reader: bool,
    reclaimed: bool,
}

impl Model {
    fn sweep(&mut self, bytes: usize) -> u64 {
        if self.retained_branches == 0 && !self.snapshot && !self.reader && !self.reclaimed {
            self.reclaimed = true;
            bytes as u64
        } else {
            0
        }
    }
}

#[test]
fn blob_custody_matches_256_seeded_protection_schedules() {
    for seed in 0..256_u64 {
        let mut rng = Seed::new(seed).rng();
        let time = Arc::new(ControlledTime::at_unix_secs(52));
        let clock =
            WorthQueryAdmissionClock::from_sampler(Arc::new(TimeSampler::new(time.clone())));
        let world = World::open_at(None, true, clock);
        let owner = world.session(OWNER);
        let old = seed.to_le_bytes();
        let staged = stage(&world, 1, &old);
        let refuse = rng.below(2) == 0;
        if refuse {
            let denial = owner
                .run_with_key(
                    AttachAsset {
                        refuse,
                        ..staged.clone()
                    },
                    &9,
                )
                .unwrap_err();
            assert!(
                format!("{denial:?}").contains("asset_refused"),
                "seed {seed}: {denial:?}"
            );
        }
        owner.run_with_key(staged, &1).unwrap();
        let forked = rng.below(2) == 0;
        let name = "blob-dst";
        if forked {
            cross_branch::cut(&world, name).unwrap();
        }
        let key = || (SettingRow::COL.key, KEYS[1].to_owned());
        let mut snapshot = (rng.below(2) == 0).then(|| owner.pin_snapshot().unwrap());
        let mut reader = (rng.below(2) == 0).then(|| {
            owner
                .blobs()
                .open_field_read(key(), SettingRow::COL.asset)
                .unwrap()
        });
        owner
            .run_with_key(stage(&world, 2, b"new payload"), &2)
            .unwrap();

        let mut model = Model {
            retained_branches: usize::from(forked),
            snapshot: snapshot.is_some(),
            reader: reader.is_some(),
            reclaimed: false,
        };
        let reclaim = |model: &mut Model| {
            assert_eq!(
                owner
                    .blobs()
                    .reclaim_unreferenced(4096)
                    .unwrap()
                    .reclaimed_bytes,
                model.sweep(old.len()),
                "seed {seed}",
            );
        };
        reclaim(&mut model);
        let first = rng.below(3);
        for release in [first, (first + 1) % 3, (first + 2) % 3] {
            match release {
                0 if model.retained_branches != 0 => {
                    owner
                        .branches()
                        .delete_branch(&BranchName::new(name).unwrap())
                        .unwrap();
                    model.retained_branches -= 1;
                }
                1 => {
                    drop(snapshot.take());
                    model.snapshot = false;
                }
                2 => {
                    if let Some(mut reader) = reader.take() {
                        let mut contents = Vec::new();
                        reader.read_to_end(&mut contents).unwrap();
                        assert_eq!(contents, old, "seed {seed}");
                    }
                    model.reader = false;
                }
                _ => {}
            }
            reclaim(&mut model);
        }
        assert!(model.reclaimed, "seed {seed}");

        if rng.below(2) == 0 {
            let bytes = b"expired staging";
            let _unattached = stage(&world, 3, bytes);
            time.advance(Duration::from_secs(16 * 60));
            assert_eq!(
                owner
                    .blobs()
                    .reclaim_unreferenced(4096)
                    .unwrap()
                    .reclaimed_bytes,
                bytes.len() as u64,
                "seed {seed}",
            );
        }
    }
}
