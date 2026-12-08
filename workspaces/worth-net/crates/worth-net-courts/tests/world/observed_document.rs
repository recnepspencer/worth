use std::{num::NonZeroUsize, time::Duration};

use worth_query_decl::facade::application_schema::{
    fragment::*,
    observed::{ObservedCapacityPolicy, ObservedCoalesce, WorthObservedChannel},
    ApplicationAbilityRef,
};

use super::schema::*;

pub struct DocumentObserved;

impl WorthObservedChannel<DocumentSchema> for DocumentObserved {
    type Key = u64;
    type Value = u64;
    type KeyField = <DocumentRow as RecordColumnMember<{ column_member("document") }>>::Selector;
    type Context = Author;
    type PublishAbility = Read;

    const WIRE_ID: &'static str = "document_observed";
    const MAX_ENTRIES: NonZeroUsize = NonZeroUsize::new(1).unwrap();
    const STALE_AFTER: Duration = Duration::from_millis(150);
    const CAPACITY_POLICY: ObservedCapacityPolicy = ObservedCapacityPolicy::RejectNew;
    const COALESCE: ObservedCoalesce = ObservedCoalesce::LatestPerKey;

    fn context() -> Self::Context {
        Author
    }

    fn key_field() -> Self::KeyField {
        DocumentRow::COL.document
    }

    fn publish_ability() -> ApplicationAbilityRef<DocumentSchema, Self::PublishAbility, Document> {
        Read::reference()
    }
}
