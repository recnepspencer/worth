use super::{AttachAsset, BlobPutOptions, SettingRow, World, OWNER};

#[test]
fn streaming_upload_reads_an_unaligned_range_after_directory_reopen() {
    use std::io::{self, Read};
    use worth_query_testkit_host::facade::host::commit_cost::{
        allocation_probe_is_installed, measure_largest_allocation,
    };
    assert!(allocation_probe_is_installed());

    struct Pattern {
        position: u64,
    }
    const LEN: u64 = 64 << 20;
    fn byte(position: u64) -> u8 {
        (position.wrapping_mul(13) ^ (position >> 12) ^ (position >> 19)) as u8
    }
    impl Read for Pattern {
        fn read(&mut self, window: &mut [u8]) -> io::Result<usize> {
            assert!(window.len() <= 256 * 1024);
            let count = (LEN - self.position).min(window.len() as u64) as usize;
            for next in &mut window[..count] {
                *next = byte(self.position);
                self.position += 1;
            }
            Ok(count)
        }
    }

    let read = |world: &World| {
        let owner = world.session(OWNER);
        let mut reader = owner
            .blobs()
            .open_field_read(
                (SettingRow::COL.key, super::super::world::KEYS[1].to_owned()),
                SettingRow::COL.asset,
            )
            .unwrap();
        let start = (48 << 20) - 13;
        let mut bytes = [0; 4096];
        assert_eq!(
            reader.read_range(start..start + 4096, &mut bytes).unwrap(),
            4096
        );
        assert!(bytes.iter().copied().eq((start..start + 4096).map(byte)));
        assert_eq!(reader.reference().byte_len(), LEN);
    };
    for path in [None, Some(super::super::directory())] {
        let world = World::open(path.as_deref(), true);
        {
            let owner = world.session(OWNER);
            let mut upload = owner
                .blobs()
                .begin_stage(BlobPutOptions::default())
                .unwrap();
            let (copied, largest) = measure_largest_allocation(|| {
                upload
                    .copy_from_reader(&mut Pattern { position: 0 })
                    .unwrap()
            });
            assert_eq!(copied, LEN);
            assert!(
                largest <= 4 << 20,
                "streaming allocated a {largest}-byte buffer"
            );
            let staging = upload.finish().unwrap();
            world.assets.0.lock().unwrap().insert(1, staging.id());
            owner
                .run_with_key(
                    AttachAsset {
                        key: super::super::world::KEYS[1].to_owned(),
                        upload: 1,
                        refuse: false,
                    },
                    &1,
                )
                .unwrap();
        }
        if let Some(path) = path {
            let lease =
                worth_query_testkit_host::facade::host::checkpoint_capture::lease(128 << 20);
            let execution = worth_execution::ExecutionRequest::leased(&lease);
            let checkpoint = world.home.checkpoint(&execution).unwrap();
            assert!(
                checkpoint.bytes() < 1 << 20,
                "checkpoint carried blob payload"
            );
            super::super::cross_branch::close(world);
            let reopened = World::open(Some(&path), false);
            read(&reopened);
            let retry = reopened
                .session(OWNER)
                .run_with_key(
                    AttachAsset {
                        key: super::super::world::KEYS[1].to_owned(),
                        upload: 1,
                        refuse: false,
                    },
                    &1,
                )
                .unwrap_err();
            use worth_query_host::facade::WorthQuerySessionRunDenial;
            let refs = match &retry {
                WorthQuerySessionRunDenial::AlreadyCommitted(receipt) => receipt.attached_blobs(),
                WorthQuerySessionRunDenial::RecoveredCommitted(receipt) => receipt.attached_blobs(),
                _ => panic!("checkpointed upload did not replay: {retry:?}"),
            };
            let key = (SettingRow::COL.key, super::super::world::KEYS[1].to_owned());
            let reader = reopened
                .session(OWNER)
                .blobs()
                .open_field_read(key, SettingRow::COL.asset)
                .unwrap();
            assert_eq!(refs, std::slice::from_ref(reader.reference()));
        } else {
            read(&world);
        }
    }
}
