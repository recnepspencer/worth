use super::schema::*;
use std::convert::Infallible;
use worth_query_decl::facade::{
    application_query::*, application_schema::StringApplicationValueBinding, WorthQuery,
};
use worth_query_host::facade::{
    ordered_index::{
        WorthQueryMultikeyIndexAdapter, WorthQueryMultikeyIndexDomain, WorthQueryMultikeyProbe,
        WorthQueryMultikeyRowEmission,
    },
    primary_graph::{
        WorthQueryManagedIndexControl, WorthQueryManagedIndexProviderStop,
        WorthQueryManagedIndexSourceRow, WorthQueryManagedIndexStop,
        WorthQueryManagedIndexTextReadDenial,
    },
};

pub struct Trigrams;
pub struct Terms;

macro_rules! posting_index {
    ($index:ident, $name:literal, $provider:literal) => {
        impl ApplicationManagedIndexBinding<DocumentSchema> for $index {
            type SourceBinding = ReadCollectionBinding;
            type ProbeBinding = StringApplicationValueBinding;
            type Entity = Document;
            const NAME: &'static str = $name;
            const PROVIDER: &'static str = $provider;
            const PROVIDER_VERSION: u32 = 1;
            const MAINTENANCE: ApplicationManagedIndexMaintenance =
                ApplicationManagedIndexMaintenance::Native {
                    cold: ApplicationManagedIndexColdSource::AdmitRebuild,
                };
        }
    };
}

posting_index!(
    Trigrams,
    "document_trigrams",
    "directory-footprint.trigrams.v1"
);
posting_index!(Terms, "document_terms", "directory-footprint.terms.v1");

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = DOCUMENTS, member,
    scope = CollectionRow::COL.name, public = true, managed_index = Trigrams,
    lanes = OneShot, order_by(DocumentView::id(), Ascending), limits = 16,
)]
pub struct FindTrigram {
    #[worth_query(scope)]
    pub collection: String,
    #[worth_query(probe)]
    pub key: String,
}

#[derive(Clone, Debug, WorthQuery)]
#[worth_query(
    schema = DocumentSchema, context = Author, namespace = DOCUMENTS, member,
    scope = CollectionRow::COL.name, public = true, managed_index = Terms,
    lanes = OneShot, order_by(DocumentView::id(), Ascending), limits = 16,
)]
pub struct FindTerm {
    #[worth_query(scope)]
    pub collection: String,
    #[worth_query(probe)]
    pub key: String,
}

pub struct BodyTrigrams;
pub struct BodyTerms;
pub type TrigramProvider = WorthQueryMultikeyIndexAdapter<BodyTrigrams>;
pub type TermProvider = WorthQueryMultikeyIndexAdapter<BodyTerms>;
type Stop = WorthQueryManagedIndexProviderStop<Infallible>;

impl WorthQueryMultikeyIndexDomain<DocumentSchema, Trigrams> for BodyTrigrams {
    type Key = [u8; 3];
    type Denial = Infallible;
    const IDENTITY: &'static str = Trigrams::PROVIDER;
    const VERSION: u32 = Trigrams::PROVIDER_VERSION;

    fn emit_row_postings(
        &self,
        row: WorthQueryManagedIndexSourceRow<'_, DocumentSchema, Trigrams>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyRowEmission<Self::Key>, Stop> {
        row.with_text(DocumentView::body(), |body| WorthQueryMultikeyRowEmission {
            doc_len: body.len().saturating_sub(2) as u64,
            postings: body
                .as_bytes()
                .array_windows::<3>()
                .map(|key| (*key, 1))
                .collect(),
        })
        .map_err(|cause| text_stop(cause, control))
    }

    fn extract_probe(
        &self,
        probe: &String,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyProbe<Self::Key>, Stop> {
        control.checkpoint(1)?;
        Ok(WorthQueryMultikeyProbe::And(
            probe.as_bytes().array_windows::<3>().copied().collect(),
        ))
    }
}

impl WorthQueryMultikeyIndexDomain<DocumentSchema, Terms> for BodyTerms {
    type Key = String;
    type Denial = Infallible;
    const IDENTITY: &'static str = Terms::PROVIDER;
    const VERSION: u32 = Terms::PROVIDER_VERSION;

    fn emit_row_postings(
        &self,
        row: WorthQueryManagedIndexSourceRow<'_, DocumentSchema, Terms>,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyRowEmission<Self::Key>, Stop> {
        row.with_text(DocumentView::body(), |body| {
            let postings: Vec<_> = body
                .split_ascii_whitespace()
                .map(|term| (term.to_owned(), 1))
                .collect();
            WorthQueryMultikeyRowEmission {
                doc_len: postings.len() as u64,
                postings,
            }
        })
        .map_err(|cause| text_stop(cause, control))
    }

    fn extract_probe(
        &self,
        probe: &String,
        control: &WorthQueryManagedIndexControl<'_>,
    ) -> Result<WorthQueryMultikeyProbe<Self::Key>, Stop> {
        control.checkpoint(1)?;
        Ok(WorthQueryMultikeyProbe::TopK {
            keys: vec![probe.clone()],
            k: 1,
        })
    }
}

fn text_stop(
    denial: WorthQueryManagedIndexTextReadDenial,
    control: &WorthQueryManagedIndexControl<'_>,
) -> Stop {
    match denial {
        WorthQueryManagedIndexTextReadDenial::Projection(cause) => control
            .refuse(WorthQueryManagedIndexStop::Projection(cause))
            .into(),
        WorthQueryManagedIndexTextReadDenial::Controlled(cause) => cause.into(),
    }
}
