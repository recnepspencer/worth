use http::{HeaderMap, HeaderValue, Method};
use worth_query_decl::facade::application_schema::{fragment::RecordSelection, ApplicationSchema};
use worth_query_host::{
    facade::{blobs::BlobFieldColumnSelector, WorthQueryUserFacingRefusal},
    InstallableProgram,
};

use crate::{
    protocol::ProblemDetails,
    router::{EndpointCall, HttpExtract, HttpRouteBuildError, RouteKind, WorthHttpRouterBuilder},
    server::WireResponse,
};
use tokio::sync::oneshot;

mod selection;
mod stream;

pub(crate) trait DownloadEndpoint<S: ApplicationSchema, P: InstallableProgram<Schema = S>>:
    Send + Sync
{
    fn serve(
        &self,
        call: EndpointCall<'_, S, P>,
        headers: &HeaderMap,
        reply: oneshot::Sender<Result<WireResponse, ProblemDetails>>,
    );
}

struct FieldDownload<Key, Field, Extractor> {
    key: Key,
    field: Field,
    extractor: Extractor,
    content_type: HeaderValue,
}

impl<S, P, Key, Field, E> DownloadEndpoint<S, P> for FieldDownload<Key, Field, E>
where
    S: ApplicationSchema,
    P: InstallableProgram<Schema = S>,
    Key: RecordSelection,
    Field: BlobFieldColumnSelector<Entity = Key::Entity> + Send + Sync + 'static,
    E: HttpExtract<Key::Value>,
{
    fn serve(
        &self,
        call: EndpointCall<'_, S, P>,
        headers: &HeaderMap,
        reply: oneshot::Sender<Result<WireResponse, ProblemDetails>>,
    ) {
        let reader = (|| {
            let key = self.extractor.extract(call.input())?;
            call.session()?
                .blobs()
                .open_field_read((self.key, key), self.field)
                .map_err(|denial| {
                    ProblemDetails::from_summary(denial.user_summary(), call.disclosure)
                })
        })();
        match reader {
            Ok(reader) => stream::serve(reader, headers, self.content_type.clone(), reply),
            Err(problem) => {
                let _ = reply.send(Err(problem));
            }
        }
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouterBuilder<S, P> {
    /// Serve an authenticated GET of a relational blob field selected by a unique key.
    ///
    /// The Home's disclosure rules govern the field before HTTP evaluates any
    /// validators or ranges. The application sets the representation's media type.
    /// Supports one byte range, including open-ended and suffix ranges.
    ///
    /// ```
    /// use http::HeaderValue;
    /// use worth_http::facade::{HttpExtract, WorthHttpRouter};
    /// use worth_query_decl::facade::application_schema::fragment::RecordSelection;
    /// use worth_query_host::{facade::blobs::BlobFieldColumnSelector, InstallableProgram};
    ///
    /// fn routes<P, Key, Field>(key: Key, field: Field, extract_key: impl HttpExtract<Key::Value>)
    /// where
    ///     P: InstallableProgram,
    ///     Key: RecordSelection,
    ///     Field: BlobFieldColumnSelector<Entity = Key::Entity> + Send + Sync + 'static,
    /// {
    ///     let router = WorthHttpRouter::<P::Schema, P>::builder()
    ///         .route_blob_download(
    ///             "/assets/{asset}/contents", key, field, extract_key,
    ///             HeaderValue::from_static("application/octet-stream"),
    ///         )
    ///         .build()
    ///         .unwrap();
    /// #   let _ = router;
    /// }
    /// ```
    pub fn route_blob_download<Key, Field, E>(
        mut self,
        path: &str,
        key: Key,
        field: Field,
        extractor: E,
        content_type: HeaderValue,
    ) -> Self
    where
        Key: RecordSelection,
        Field: BlobFieldColumnSelector<Entity = Key::Entity> + Send + Sync + 'static,
        E: HttpExtract<Key::Value>,
    {
        if E::READS_BODY {
            self.error
                .get_or_insert(HttpRouteBuildError::DownloadExtractorReadsBody);
        }
        self.push(
            Method::GET,
            path,
            RouteKind::BlobDownload(Box::new(FieldDownload {
                key,
                field,
                extractor,
                content_type,
            })),
        )
    }
}
