use super::*;
use worth_store_physical_backend::{
    ArtifactAppendOutcome, ArtifactAppendRange, ArtifactTreeDirectory, MediaFaultDirective,
};

#[test]
fn indeterminate_checkpoint_append_releases_the_live_stream_but_keeps_its_record() {
    for seed in 0_u64..256 {
        let mut random = seed.wrapping_add(1).wrapping_mul(0x9e3779b97f4a7c15);
        random ^= random >> 29;
        let preceding_appends = random % 4;
        let sequence = 1 + (random >> 5) % 4096;
        let root = tempfile::tempdir().unwrap();
        let admission = FilesystemMediaAdmission::certification(
            FilesystemAccessPosture::CoordinatedServiceAccount,
        );
        let authority = admission.fault_schedule_authority();
        let activation = authority.one_shot_activation();
        let rule = authority
            .rule(
                MediaOperationRole::PositionedWrite,
                1,
                MediaFaultDirective::IndeterminateAfterEffect,
            )
            .for_nth_identified_operation_after_activation(
                activation.clone(),
                NonZeroU64::new(preceding_appends + 1).unwrap(),
            );
        let schedule = authority.schedule(vec![rule]).unwrap();
        let runtime = PhysicalStore::admit(
            PhysicalRuntimeAdmission::new(worth_execution::MonotonicClock::system(), root.path())
                .unwrap(),
        )
        .unwrap();
        let TransitionOutcome::Success(owned) = runtime
            .try_admit_filesystem_media(admission.with_fault_schedule(schedule))
            .into_raw()
        else {
            panic!("fault-scheduled media must admit")
        };
        let media = owned.record_serving_media();
        let journal = PhysicalEffectJournal::new(media);
        let tree = media.artifact_tree();
        let candidate = ArtifactTreeDirectory::staging()
            .file("checkpoint.candidate")
            .unwrap();
        let creation = stream_step(media, &journal, 1, create(sequence));
        tree.write_new(&candidate, &[0; 64]).unwrap();
        journal.finish(media, creation).unwrap();
        let opened = journal.live_stream_count();
        assert_eq!(opened, 1, "seed {seed}");

        activation.arm().unwrap();
        for index in 0..=preceding_appends {
            let offset = (index + 1) * 64;
            let prepared = stream_step(media, &journal, 2 + index, (sequence, append(offset)));
            let result = tree.append_artifact_exact_at(
                &candidate,
                ArtifactAppendRange::new(offset, 64).unwrap(),
                &[index as u8; 64],
            );
            if index != preceding_appends {
                assert!(
                    matches!(result, ArtifactAppendOutcome::Completed(_)),
                    "seed {seed}"
                );
                journal.finish(media, prepared).unwrap();
            } else {
                assert!(
                    matches!(result, ArtifactAppendOutcome::Indeterminate(_)),
                    "seed {seed}"
                );
                journal.retain(media, prepared).unwrap();
            }
        }
        let open = journal.live_stream_count();
        let retained = inventory(media);
        assert_eq!(open, 0, "seed {seed}");
        assert_eq!(retained.obligations().len(), 1, "seed {seed}");
        assert_eq!(
            retained.obligations()[0].target(),
            PhysicalWorkRecoveryTarget::Checkpoint {
                sequence,
                action: create(sequence).1
            },
            "seed {seed}",
        );
        record_trace(
            seed,
            preceding_appends,
            opened == 1,
            open != 0,
            !retained.obligations().is_empty(),
        );
    }
}

fn record_trace(seed: u64, preceding_appends: u64, opened: bool, open: bool, retained: bool) {
    let Some(directory) = std::env::var_os("WORTH_STORE_WAL_RECOVERY_ITF_DIR") else {
        return;
    };
    let init = r#"{"streamOpen":false,"creationRecord":false,"checkpointFaulted":false}"#;
    let live =
        format!(r#"{{"streamOpen":{opened},"creationRecord":true,"checkpointFaulted":false}}"#);
    let fault =
        format!(r#"{{"streamOpen":{open},"creationRecord":{retained},"checkpointFaulted":true}}"#);
    let states = std::iter::once(init)
        .chain(std::iter::repeat_n(
            live.as_str(),
            1 + preceding_appends as usize,
        ))
        .chain(std::iter::once(fault.as_str()))
        .collect::<Vec<_>>()
        .join(",");
    let trace = format!(
        r#"{{"vars":["streamOpen","creationRecord","checkpointFaulted"],"states":[{states}]}}"#
    );
    std::fs::write(
        std::path::Path::new(&directory).join(format!("stream-{seed:03}.itf.json")),
        trace,
    )
    .unwrap();
}
