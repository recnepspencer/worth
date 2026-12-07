//! Governed subscriptions of a global principal wake only for what they read,
//! and for every authority change: a branch grant, or any registry revision.
use std::sync::Arc;

use worth_query_decl::facade::{WorthQuery, WorthQueryRow};
use worth_query_host::facade::{
    primary_graph::BridgeLiveSubscriptionWake, WorthQueryTypedLiveRefreshDenial,
};

use super::forked_home::on_each_medium;
use super::program::SITE;
use super::registry_court::set_status;
use super::roles::PublishDocument;
use super::schema::{
    Approve, ApproveDocument, Document, DocumentRow, DocumentView, Qms, QmsSchema, QMS,
};
use super::{revoke, Session};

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

/// A document's key alone: its approval is a field the view never reads.
#[derive(Clone, Debug, Eq, PartialEq, WorthQueryRow)]
#[worth_query(schema = QmsSchema, root = Document, namespace = QMS, member)]
pub struct DocumentKeyView {
    #[worth_query(field = DocumentRow::COL.document_id)]
    pub id: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = QmsSchema, context = Qms, namespace = QMS, member,
    result = DocumentKeyView, root = Document, scope = DocumentRow::COL.document_id,
    ability = Approve::reference(), cardinality = ExactlyOne, limits = 1,
    live = whole_result,
)]
pub struct WatchDocumentKey {
    #[worth_query(scope)]
    pub document: String,
}

fn publish(admin: &Session<'_>, document: &str) {
    admin
        .run(PublishDocument {
            site: SITE.into(),
            document: document.into(),
        })
        .unwrap();
}

fn approve(approver: &Session<'_>, document: &str, approved: bool) {
    approver
        .run(ApproveDocument {
            document: document.into(),
            approved,
        })
        .unwrap();
}

#[test]
fn a_global_principal_subscription_wakes_only_for_what_it_reads() {
    on_each_medium("global-principal-quiet", |world| {
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let key_wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let reader = world.session("alice").with_live_wake(Arc::clone(&wake));
        let key_reader = world.session("alice").with_live_wake(Arc::clone(&key_wake));
        let admin = world.session("admin");
        let mut watched = reader
            .subscribe(WatchDocument {
                document: "D1".into(),
            })
            .unwrap();
        let mut key_only = key_reader
            .subscribe(WatchDocumentKey {
                document: "D1".into(),
            })
            .unwrap();
        assert!(!watched.current().unwrap()[0].approved);
        let (idle, key_idle) = (wake.generation(), key_wake.generation());

        publish(&admin, "D6");
        assert_eq!(wake.generation(), idle, "another document is unwatched");
        assert_eq!(key_wake.generation(), key_idle);

        approve(&reader, "D1", true);
        assert_eq!(key_wake.generation(), key_idle, "approval is unread");
        assert!(matches!(key_only.refresh(&key_reader), Ok(None)));
        assert_eq!(key_only.current().unwrap()[0].id, "D1");

        assert_eq!(wake.generation(), idle + 1, "the watched field moved");
        assert!(watched.refresh(&reader).unwrap().unwrap()[0].approved);
    });
}

#[test]
fn a_branch_grant_revocation_wakes_a_global_principal_subscription() {
    on_each_medium("global-principal-grant", |world| {
        let wake = Arc::new(BridgeLiveSubscriptionWake::default());
        let reader = world.session("alice").with_live_wake(Arc::clone(&wake));
        let admin = world.session("admin");
        let mut subscription = reader
            .subscribe(WatchDocument {
                document: "D1".into(),
            })
            .unwrap();
        assert_eq!(subscription.current().unwrap()[0].id, "D1");
        let idle = wake.generation();

        revoke(&admin, "alice-approves-d1");
        assert_eq!(wake.generation(), idle + 1);
        assert!(matches!(
            subscription.refresh(&reader),
            Err(WorthQueryTypedLiveRefreshDenial::AuthorizationDenied(_))
        ));
        assert!(subscription.current().is_none());
    });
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
        publish(&admin, "D6");
        let after_publication = wake.generation();
        assert!(matches!(
            subscription.refresh(&reader),
            Err(WorthQueryTypedLiveRefreshDenial::StalePrincipal)
        ));
        assert!(subscription.current().is_none());
        assert_eq!(after_publication, generation + 1);
    });
}
