//! A branch wake still gives a governed subscription a chance to re-admit a global principal.
use std::sync::Arc;

use worth_query_decl::facade::WorthQuery;
use worth_query_host::facade::{
    primary_graph::BridgeLiveSubscriptionWake, WorthQueryTypedLiveRefreshDenial,
};

use super::forked_home::on_each_medium;
use super::program::SITE;
use super::registry_court::set_status;
use super::roles::PublishDocument;
use super::schema::{Approve, Document, DocumentRow, DocumentView, Qms, QmsSchema, QMS};

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    result = DocumentView, root = Document, scope = DocumentRow::COL.document_id,
    ability = Approve::reference(), cardinality = ExactlyOne, limits = 1,
    live = whole_result,
)]
pub struct WatchDocument {
    #[worth_query(scope)]
    pub document: String,
}

#[test]
fn a_branch_publication_wakes_a_subscription_after_global_principal_revocation() {
    on_each_medium("global-principal-live", |world| {
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let reader = world.session("alice").with_live_wake(Arc::clone(&wake));
        let admin = world.session("admin");
        let mut subscription = reader
            .subscribe(WatchDocument {
                document: "D1".into(),
            })
            .unwrap();
        assert_eq!(subscription.current().unwrap()[0].id, "D1");

        set_status(&admin, SITE, "alice", false).unwrap();
        let generation = wake.generation();
        admin
            .run(PublishDocument {
                site: SITE.into(),
                document: "D6".into(),
            })
            .unwrap();
        let after_publication = wake.generation();
        assert!(matches!(
            subscription.refresh(&reader),
            Err(WorthQueryTypedLiveRefreshDenial::StalePrincipal)
        ));
        assert!(subscription.current().is_none());
        assert_eq!(after_publication, generation + 1);
    });
}
