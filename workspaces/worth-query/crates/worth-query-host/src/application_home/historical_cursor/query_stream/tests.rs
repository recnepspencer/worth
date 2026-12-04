use super::map_query_denial;
use crate::facade::historical_cursor::{
    HistoricalReadDenial, SchemaId, SchemaVersionId, SchemaVersionIdentity,
};
use worth_query_execution::facade::primary_graph::{
    WorthQueryApplicationQueryAdmissionDenial as Admission,
    WorthQueryApplicationQueryAdmissionDenialKind as Kind,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationRequestQueryDenial as Query;

#[test]
fn cursor_read_classifies_admission_stops_and_keeps_unsupported_meaning_distinct() {
    let schema = SchemaVersionIdentity::new(SchemaId("cursor".into()), SchemaVersionId(1), [1; 32])
        .expect("schema binding");
    for kind in [
        Kind::Cancelled,
        Kind::DeadlineExceeded,
        Kind::WorkLimitExceeded,
    ] {
        assert!(matches!(
            map_query_denial(Query::Admission(Admission::new(kind, "window")), &schema),
            HistoricalReadDenial::RequestStopped,
        ));
    }

    assert!(matches!(
        map_query_denial(
            Query::Admission(Admission::new(Kind::BasisUnsupported, "window")),
            &schema,
        ),
        HistoricalReadDenial::UnsupportedHistoricalMeaning { schema_version } if schema_version == schema,
    ));
}
