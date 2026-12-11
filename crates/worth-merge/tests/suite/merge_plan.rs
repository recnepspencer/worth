//! A merge plan's digest names what it decides, not how it was assembled.
use worth_id::CommitId;
use worth_merge::{Error, MergePlan, MergePlanDigest};

fn commit(byte: u8) -> CommitId {
    CommitId::from_bytes([byte; 32])
}

#[test]
fn the_digest_ignores_resolution_order_and_repeated_bases() {
    let mut forward = MergePlan::new(commit(1), commit(2), &[commit(7), commit(3)]);
    forward.resolve(b"alpha", b"1").unwrap();
    forward.resolve(b"beta", b"2").unwrap();
    let mut backward = MergePlan::new(commit(1), commit(2), &[commit(3), commit(7), commit(3)]);
    backward.resolve(b"beta", b"2").unwrap();
    backward.resolve(b"alpha", b"1").unwrap();
    assert_eq!(forward.digest(), backward.digest());
    assert_eq!(backward.bases(), &[commit(3), commit(7)]);
    assert_eq!(forward.len(), 2);
}

#[test]
fn the_digest_changes_with_direction_resolution_and_framing() {
    let plan = |target, source, entries: &[(&[u8], &[u8])]| {
        let mut plan = MergePlan::new(commit(target), commit(source), &[commit(9)]);
        for (subject, resolution) in entries {
            plan.resolve(subject, resolution).unwrap();
        }
        plan.digest()
    };
    let base = plan(1, 2, &[(b"ab", b"c")]);
    assert_ne!(
        base,
        plan(2, 1, &[(b"ab", b"c")]),
        "direction is part of the plan"
    );
    assert_ne!(
        base,
        plan(1, 2, &[(b"ab", b"d")]),
        "the resolution is part of the plan"
    );
    assert_ne!(
        base,
        plan(1, 2, &[(b"a", b"bc")]),
        "subject and resolution are framed"
    );
    assert_ne!(base, plan(1, 2, &[]), "an empty plan differs");
    assert_eq!(
        base,
        plan(1, 2, &[(b"ab", b"c")]),
        "the digest is a pure function"
    );
}

#[test]
fn a_subject_resolves_once() {
    let mut plan = MergePlan::new(commit(1), commit(2), &[]);
    plan.resolve(b"stock", b"65").unwrap();
    let before = plan.digest();
    assert_eq!(
        plan.resolve(b"stock", b"0"),
        Err(Error::DuplicatePlanSubject)
    );
    assert_eq!(
        plan.digest(),
        before,
        "a refused resolution leaves the plan unchanged"
    );
}

#[test]
fn a_digest_round_trips_through_its_bytes_and_its_text() {
    let mut plan = MergePlan::new(commit(1), commit(2), &[commit(3)]);
    plan.resolve(b"stock", b"65").unwrap();
    let digest = plan.digest();
    assert_eq!(MergePlanDigest::from_bytes(digest.to_bytes()), digest);
    assert_eq!(digest.as_bytes(), &digest.to_bytes());
    let text = digest.to_string();
    assert_eq!(text.parse::<MergePlanDigest>(), Ok(digest));
    assert_eq!(text.to_uppercase().parse::<MergePlanDigest>(), Ok(digest));
    for malformed in [
        &text[1..],
        "",
        &format!("{text}0"),
        &text.replacen(|_: char| true, "g", 1),
    ] {
        assert_eq!(
            malformed.parse::<MergePlanDigest>(),
            Err(Error::MalformedPlanDigest),
            "{malformed:?}"
        );
    }
}
