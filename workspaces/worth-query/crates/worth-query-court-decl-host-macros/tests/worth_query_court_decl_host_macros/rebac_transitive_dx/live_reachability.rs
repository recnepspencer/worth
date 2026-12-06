//! A whole-result READ subscription through the materialized folder hierarchy.
use std::sync::Arc;

use worth_query_decl::facade::{WorthQuery, WorthQueryRow};
use worth_query_host::facade::{
    admission::authenticated_principal::WorthQueryAdmissionClock,
    primary_graph::BridgeLiveSubscriptionWake, WorthQueryTypedLiveRefreshDenial,
};

use super::program::{open_memory, principal};
use super::schema::{
    Desktop, Document, DocumentRow, EditGraph, GraphEdit, ReadMaterialized, TransitiveSchema,
    TRANSITIVE,
};

#[derive(Clone, Debug, WorthQueryRow)]
#[worth_query(schema = TransitiveSchema, root = Document, namespace = TRANSITIVE, member)]
pub struct IndexedDocument {
    #[worth_query(field = DocumentRow::COL.doc_id)]
    pub id: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = TransitiveSchema, context = Desktop, namespace = TRANSITIVE, member,
    result = IndexedDocument, root = Document, scope = DocumentRow::COL.doc_id,
    ability = ReadMaterialized::reference(), cardinality = ExactlyOne, limits = 1,
    live = whole_result,
)]
pub struct ReadIndexedDocument {
    #[worth_query(scope)]
    pub id: String,
}

#[test]
fn unlinking_an_indexed_read_path_wakes_and_withholds_rows() {
    let clock = WorthQueryAdmissionClock::system();
    let home = open_memory(&clock);
    let wake = Arc::new(BridgeLiveSubscriptionWake::default());
    let reader = home
        .session(principal(&home, &clock, "alice"))
        .with_live_wake(Arc::clone(&wake));
    let admin = home.session(principal(&home, &clock, "admin"));
    let mut subscription = reader
        .subscribe(ReadIndexedDocument { id: "D2".into() })
        .unwrap();
    assert_eq!(subscription.current().unwrap()[0].id, "D2");
    let idle = wake.generation();
    admin
        .run(EditGraph {
            admin_folder: "F_ADMIN".into(),
            edit: GraphEdit::TouchNote {
                doc: "D4".into(),
                note: 42,
            },
        })
        .unwrap();
    assert_eq!(
        wake.generation(),
        idle,
        "an unrelated field cannot affect the READ path"
    );

    admin
        .run(EditGraph {
            admin_folder: "F_ADMIN".into(),
            edit: GraphEdit::UnlinkSubfolder {
                from: "F1".into(),
                to: "F2".into(),
            },
        })
        .unwrap();
    let after_cut = wake.generation();
    assert!(matches!(
        subscription.refresh(&reader),
        Err(WorthQueryTypedLiveRefreshDenial::AuthorizationDenied(_))
    ));
    assert!(subscription.current().is_none());
    assert_eq!(
        after_cut,
        idle + 1,
        "cutting the only READ path must wake before polling"
    );
}
