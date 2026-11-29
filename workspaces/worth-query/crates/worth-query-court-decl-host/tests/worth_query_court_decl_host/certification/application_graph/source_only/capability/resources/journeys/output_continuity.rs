use super::*;
use worth_runtime_bridge::facade::observe_conditional_views_for_test;
use worth_query_testkit_certification_operation::facade::certification::source_only::capability::resources::definition::{
    HideAfterSupersessionResource, HideAfterTimeoutResource,
};

#[test]
fn stale_refresh_timeout_hides_the_retained_result() {
    let host = published();
    let scope = request_scope();
    let actor = host::authenticate(&host, 1, &scope);
    let request = host.application.runtime().request(&actor, &scope);
    let resources = request.resources();
    let clock = &host.contacts.resource_clock;
    let provider = &host.contacts.resource;

    clock.milliseconds(10);
    let mut handle = resources
        .start::<HideAfterTimeoutResource>(15)
        .unwrap_or_else(|stop| panic!("resource start: {:?}", stop.into_parts().1));
    let receipt = handle.receipt();
    provider.send(0, 101).unwrap();
    let (progress, views) = observe_conditional_views_for_test(|| resources.advance(&mut handle));
    progress.unwrap();
    assert_eq!(
        views, 1,
        "frame admission, commit and cleanup share one Bridge view"
    );
    let result = || {
        resources
            .with_result_governed(
                &receipt,
                metadata::admit(&host, &actor, &scope).unwrap(),
                |value| *value,
            )
            .unwrap()
    };

    clock.milliseconds(60);
    resources.advance(&mut handle).unwrap();
    assert_eq!(provider.counts(), (2, 1, 1));
    clock.milliseconds(64);
    resources.advance(&mut handle).unwrap();
    assert_eq!(result(), Some(101));

    clock.milliseconds(65);
    assert_eq!(
        resources.advance(&mut handle).unwrap_err().kind(),
        WorthQueryResourceStopKind::Cleanup
    );
    assert_eq!(provider.counts(), (2, 1, 2));
    assert_eq!(result(), None);

    clock.milliseconds(75);
    let (progress, views) = observe_conditional_views_for_test(|| resources.advance(&mut handle));
    progress.unwrap();
    assert_eq!(views, 1, "retry advances on the original Bridge owner");
    provider.send(2, 202).unwrap();
    resources.advance(&mut handle).unwrap();
    assert_eq!(result(), Some(202));
    resources.close(&mut handle).unwrap();
}

#[test]
fn stale_refresh_supersession_hides_the_retained_result() {
    let host = published();
    let scope = request_scope();
    let actor = host::authenticate(&host, 1, &scope);
    let request = host.application.runtime().request(&actor, &scope);
    let resources = request.resources();
    let clock = &host.contacts.resource_clock;
    let provider = &host.contacts.resource;

    clock.milliseconds(10);
    let mut handle = resources
        .start::<HideAfterSupersessionResource>(15)
        .unwrap_or_else(|stop| panic!("resource start: {:?}", stop.into_parts().1));
    let receipt = handle.receipt();
    provider.send(0, 101).unwrap();
    resources.advance(&mut handle).unwrap();
    let result = || {
        resources
            .with_result_governed(
                &receipt,
                metadata::admit(&host, &actor, &scope).unwrap(),
                |value| *value,
            )
            .unwrap()
    };

    clock.milliseconds(60);
    resources.advance(&mut handle).unwrap();
    assert_eq!(provider.counts(), (2, 1, 1));
    assert_eq!(result(), Some(101));

    let WorthQueryResourceRevalidation::Replaced(lineage) =
        resources.revalidate_with_outcome(&mut handle).unwrap()
    else {
        panic!("expected a replacement with its Bridge lineage");
    };
    assert_ne!(
        lineage.prior_request().request_identity(),
        lineage.newer_request().request_identity(),
    );
    assert_eq!(provider.counts(), (3, 1, 2));
    assert!(provider.send(1, 999).is_err());
    assert_eq!(result(), None);

    provider.send(2, 202).unwrap();
    resources.advance(&mut handle).unwrap();
    assert_eq!(result(), Some(202));
    resources.close(&mut handle).unwrap();
}
