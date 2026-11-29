use super::*;
use worth_query_host::facade::application_entry::{
    WorthQueryGovernedHistoryCompleteness as Completeness, WorthQueryGovernedHistoryLimits,
    WorthQueryGovernedReadAccess,
};

#[test]
fn a_fresh_governed_request_resolves_only_disclosed_history_and_reports_its_page_bound() {
    let application = publish_on_first_program_for_workflow_scale();
    let runtime = application.runtime();
    let branch = runtime.current_world();
    let root = observe(&application);
    let older = stimuli::retention(&application, branch, 8, 94_040, false);
    let older_basis = observe(&application);
    let _newer = stimuli::retention(&application, branch, 9, 94_041, false);
    let head = observe(&application);
    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let subject = || query::Input { identity: DOCUMENT_IDENTITY.to_owned() };
    let input = || capability::Input { identity: DOCUMENT_IDENTITY.to_owned() };
    let read = || WorthQueryGovernedReadAccess::new(
        capability::PayloadCapability::reference(), capability::PayloadRead::reference(), input(),
    );
    let metadata = || WorthQueryGovernedReadAccess::new(
        capability::MetadataCapability::reference(), capability::MetadataRead::reference(), input(),
    );
    let bounds = |pages| WorthQueryGovernedHistoryLimits {
        capture: capture_limits(), page: limits(), maximum_pages: NonZeroUsize::new(pages).unwrap(),
    };
    let mut reference = None;
    let mut imported = false;
    runtime.with_application_advancement(&scope, |phase| {
        let request = runtime.request(&principal, &scope);
        let completeness = request.at(&head).query(subject())
            .read_history_governed_in_advancement::<GovernedChanges, _, _, _, _, _, _>(
                &phase, read(), metadata(), bounds(16), |page| {
                    if page.entries().any(|entry| entry.commit_id() == older.commit_reference().commit_id) {
                        reference = page.producer_reference();
                    }
                    if page.is_root_import() {
                        imported = true;
                        assert_eq!(page.producer_reference(), None);
                    }
                },
            ).unwrap();
        assert_eq!(completeness, Completeness::Complete);
    }).unwrap();
    let reference = reference.expect("the exact governed occurrence has a reference").to_string().parse().unwrap();
    assert!(imported);

    // This is a new advancement and a new governed request for each resolution.
    let resolve = |basis: &Root, pages| runtime.with_application_advancement(&scope, |phase| {
        runtime.request(&principal, &scope).at(basis).query(subject())
            .resolve_history_reference_in_advancement::<GovernedChanges, _, _, _, _, _, _>(
                &phase, read(), metadata(), bounds(pages), reference,
            ).unwrap()
    }).unwrap();
    let (resolved, completeness) = resolve(&head, 16);
    assert_eq!(completeness, Completeness::Complete);
    let resolved = resolved.expect("the prior occurrence is disclosed");
    assert_eq!(resolved.reference, reference);
    assert_eq!(resolved.disclosed_rows, NonZeroUsize::MIN);
    assert_eq!(resolve(&head, 1), (None, Completeness::PageLimitReached));
    assert_eq!(resolve(&root, 16), (None, Completeness::Complete));
    drop(older_basis);
}

#[test]
fn a_governed_history_cursor_rejects_an_out_of_sequence_continuation() {
    let application = publish_on_first_program_for_workflow_scale();
    let runtime = application.runtime();
    let _root = observe(&application);
    let _commit = stimuli::retention(&application, runtime.current_world(), 8, 94_044, false);
    let head = observe(&application);
    let subjects = capture_governed(&application);
    let mut cursor = open_governed(&application, &subjects, &head);
    let first = page_governed(&application, &subjects, &mut cursor, &head,
        capabilities(&application), limits().maximum_owned_bytes).unwrap();
    assert!(first.continuation().is_some());

    let scope = request_scope();
    let principal = authenticate_operator(runtime.installed_schema(), &scope);
    let (payload, metadata) = capabilities(&application);
    runtime.with_application_advancement(&scope, |phase| {
        let history = runtime.installed_schema().installed_history_query::<GovernedChanges>().unwrap();
        let truth = head.select_on(&phase, runtime).unwrap();
        let security = runtime.on_branch(runtime.current_world()).select(&phase).unwrap();
        let result = runtime.read_governed_application_history(
            &phase, &history, &principal, &subjects, &mut cursor, security, &truth,
            payload, metadata, &scope, limits(), None,
        );
        assert!(matches!(result, Err(WorthQueryApplicationHistoryDenial::InvalidContinuation)));
    }).unwrap();
}
