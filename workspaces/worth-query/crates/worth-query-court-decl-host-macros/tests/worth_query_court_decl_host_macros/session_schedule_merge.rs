//! S22: an occurrence of a recurring rule fired on two branches lands once when
//! they merge, and the merged target does not fire it again, on each medium.
use super::*;
use worth_query_host::facade::branches::{BranchName, MergeOutcome, PreviewOutcome};

/// The rule as the session's branch holds it.
fn rule(session: &worth_query_host::Session<'_, Program>) -> RuleRow {
    let rows = session
        .query_result(ReadRules { hub: "hub".into() })
        .unwrap();
    let [row]: [RuleRow; 1] = rows.into_rows().try_into().unwrap();
    row
}

/// How many occurrences catching the session's branch up to the first due time fires.
fn fired_on(
    session: &worth_query_host::Session<'_, Program>,
    clock: &worth_query_host::facade::temporal_contribution::WorthQueryDesktopClockHandle<Clock>,
) -> usize {
    let now = WorthQueryClockCoordinate::from_nanoseconds(10);
    let policy = WorthQueryTemporalCatchUpPolicy::bounded(1).unwrap();
    let report = session
        .schedule()
        .catch_up_until::<Recurrence>(clock, now, policy);
    report.expect("the branch catches up").fired()
}

#[test]
fn an_occurrence_fired_on_both_branches_lands_once_and_is_not_fired_again() {
    let clock = WorthQueryAdmissionClock::system();
    lands_once(Home::open_memory(config(&clock)).unwrap(), &clock);
    let directory = TestDirectory::new("recurring-merge");
    let home = Home::open_directory(directory.path(), config(&clock));
    lands_once(home.expect("the Directory Home opens"), &clock);
}

fn lands_once(home: Home<Program>, clock: &WorthQueryAdmissionClock) {
    let production = home.local_session(owner(), clock).unwrap();
    let branches = production.branches();
    let main = production.branch();
    let clock_authority = home.desktop_clock::<Recurrence>().unwrap();
    let at = branches.observe(main).unwrap().revision();
    let name = BranchName::new("draft").unwrap();
    let draft = branches.create_branch(main, &name, at).unwrap().branch();
    assert_eq!(
        fired_on(&production, &clock_authority),
        1,
        "main fires the due occurrence"
    );
    let on_draft = home.local_session(owner(), clock).unwrap().on_branch(draft);
    assert_eq!(
        fired_on(&on_draft, &clock_authority),
        1,
        "the branch fires the same occurrence"
    );
    assert_eq!(rule(&on_draft).fired, 1);

    // Both sides recorded the one occurrence alike, so nothing conflicts and
    // nothing is counted twice.
    let PreviewOutcome::Preview(preview) = branches.preview_merge(main, draft).unwrap() else {
        panic!("both branches moved");
    };
    assert!(preview.conflicts().is_empty(), "{preview:?}");
    let review = *preview.review().expect("a whole preview");
    let merged = branches.merge(main, draft, &review);
    assert!(
        matches!(merged, Ok(MergeOutcome::Merged { .. })),
        "{merged:?}"
    );
    let merged = rule(&production);
    assert_eq!(merged.fired, 1, "the occurrence landed once: {merged:?}");
    assert_eq!(
        fired_on(&production, &clock_authority),
        0,
        "and is not fired again"
    );
    drop((production, on_draft, clock_authority));
    home.retire(DEFAULT_HOST_EXECUTION_POLICY).unwrap();
}
