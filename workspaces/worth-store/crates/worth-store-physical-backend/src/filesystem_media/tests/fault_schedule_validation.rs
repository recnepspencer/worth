use super::super::*;
use worth_proof::TransitionOutcome;

#[test]
fn schedules_reject_ambiguous_or_semantically_impossible_matches() {
    let zero = MediaFaultSchedule::for_certification(vec![MediaFaultRule::for_certification(
        MediaOperationRole::PositionedWrite,
        0,
        MediaFaultDirective::AllowPrefix { bytes: 1 },
    )]);
    assert!(matches!(zero, Err(MediaFaultScheduleDenial::ZeroOrdinal)));

    let mismatch = MediaFaultSchedule::for_certification(vec![MediaFaultRule::for_certification(
        MediaOperationRole::ReadMetadata,
        1,
        MediaFaultDirective::AllowPrefix { bytes: 1 },
    )]);
    assert!(matches!(
        mismatch,
        Err(MediaFaultScheduleDenial::DirectiveRoleMismatch)
    ));

    let rule = || {
        MediaFaultRule::for_certification(
            MediaOperationRole::PositionedRead,
            1,
            MediaFaultDirective::FailBefore {
                kind: std::io::ErrorKind::Other,
                raw_os_error: None,
            },
        )
    };
    let duplicate = MediaFaultSchedule::for_certification(vec![rule(), rule()]);
    assert!(matches!(
        duplicate,
        Err(MediaFaultScheduleDenial::DuplicateSemanticMatch)
    ));

    let pause_then_fail =
        MediaFaultSchedule::for_certification(vec![MediaFaultRule::for_certification(
            MediaOperationRole::PositionedRead,
            2,
            MediaFaultDirective::PauseBeforeThenFailBefore {
                gate: MediaPauseGate::for_certification(),
                kind: std::io::ErrorKind::Other,
                raw_os_error: None,
            },
        )]);
    assert!(pause_then_fail.is_ok());

    let activation = CertificationMediaFaultActivation::for_certification();
    let activated_rule = |ordinal| {
        MediaFaultRule::for_certification(
            MediaOperationRole::PositionedRead,
            ordinal,
            MediaFaultDirective::PauseBefore(MediaPauseGate::for_certification()),
        )
        .for_next_identified_operation_after_activation(activation.clone())
    };
    let duplicate_activated =
        MediaFaultSchedule::for_certification(vec![activated_rule(1), activated_rule(99)]);
    assert!(matches!(
        duplicate_activated,
        Err(MediaFaultScheduleDenial::DuplicateSemanticMatch)
    ));
}

/// A caller overlaps independent effects (candidate synchronizations) only
/// on media whose installed rules are not keyed to its operation sequence.
#[test]
fn media_orders_operations_exactly_only_under_a_fault_schedule() {
    let parent = tempfile::tempdir().unwrap();
    let qualified = |name: &str, schedule| {
        let request = FilesystemQualificationRequest::certification(
            parent.path().join(name),
            FilesystemAccessPosture::CoordinatedServiceAccount,
        )
        .with_fault_schedule(schedule);
        match FilesystemMediaOwner::qualify(request).into_raw() {
            TransitionOutcome::Success(media) => media,
            _ => panic!("qualification failed"),
        }
    };
    assert!(!qualified("plain", MediaFaultSchedule::default()).orders_operations_exactly());
    let never = MediaFaultRule::for_certification(
        MediaOperationRole::AtomicReplace,
        u64::MAX,
        MediaFaultDirective::FailBefore {
            kind: std::io::ErrorKind::Other,
            raw_os_error: None,
        },
    );
    let schedule = MediaFaultSchedule::for_certification(vec![never]).unwrap();
    assert!(qualified("scheduled", schedule).orders_operations_exactly());
}
