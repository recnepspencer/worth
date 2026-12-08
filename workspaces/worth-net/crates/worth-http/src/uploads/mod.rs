use std::time::Duration;

use bytes::Bytes;
use http::{header, HeaderMap, HeaderValue, Method, Response, StatusCode};
use http_body_util::Full;
use worth_query_decl::facade::application_schema::ApplicationSchema;
use worth_query_host::{
    facade::{
        blobs::{BlobAccessDenial, ResumableUploadDenial},
        WorthQueryUserFacingRefusal,
    },
    InstallableProgram,
};

use crate::{
    protocol::{
        json, single, HttpDisclosurePosture, HttpResponse, ProblemDetails, ProtocolHeaders,
    },
    router::{
        EndpointCall, HttpRouteBuildError, IncomingBody, RouteKind, StreamingRequestEndpoint,
        WorthHttpRouterBuilder,
    },
};

const TOKEN: &str = "upload-token";
const OFFSET: &str = "upload-offset";
const LENGTH: &str = "upload-length";
const CHUNK_BYTES: usize = 256 * 1024;

/// Per-route limits for a durable upload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResumableUploadLimits {
    pub max_upload_bytes: u64,
    pub max_patch_chunk_bytes: u64,
    pub ttl: Duration,
}

impl Default for ResumableUploadLimits {
    fn default() -> Self {
        Self {
            max_upload_bytes: 256 * 1024 * 1024,
            max_patch_chunk_bytes: 4 * 1024 * 1024,
            ttl: Duration::from_secs(15 * 60),
        }
    }
}

#[derive(Clone, Copy)]
enum Operation {
    Create,
    Status,
    Append,
    Abort,
    Finish,
}

struct UploadRoute {
    limits: ResumableUploadLimits,
    operation: Operation,
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> StreamingRequestEndpoint<S, P>
    for UploadRoute
{
    fn validate_headers(&self, headers: &ProtocolHeaders) -> Result<(), ProblemDetails> {
        if headers.as_of.is_some() || headers.head.is_some() || headers.key.is_some() {
            return Err(ProblemDetails::bad_request());
        }
        Ok(())
    }

    fn execute(
        &self,
        call: EndpointCall<'_, S, P>,
        headers: &HeaderMap,
        mut body: IncomingBody<'_>,
        _: usize,
    ) -> Result<HttpResponse, ProblemDetails> {
        let session = call.session()?;
        let blobs = session.blobs();
        let disclose = |denial| refusal(denial, call.disclosure);
        if matches!(self.operation, Operation::Create) {
            let length = number(headers, LENGTH)?;
            let upload = match blobs.begin_resumable_stage(
                length,
                self.limits.max_upload_bytes,
                self.limits.ttl,
            ) {
                Ok(upload) => upload,
                Err(denial) => return disclose(denial),
            };
            let location = format!("{}/{}", call.uri.path().trim_end_matches('/'), upload.id);
            return Ok(Response::builder()
                .status(StatusCode::CREATED)
                .header(header::CACHE_CONTROL, "no-store")
                .header(header::LOCATION, location)
                .header(TOKEN, upload.token)
                .header(OFFSET, "0")
                .body(Full::new(Bytes::new()))
                .expect("validated upload coordinates"));
        }
        let input = call.input();
        let (_, id) = input
            .path_parameters()
            .filter(|(name, _)| *name == "upload")
            .last()
            .ok_or_else(ProblemDetails::missing)?;
        let token = single(headers, TOKEN)?.ok_or_else(ProblemDetails::missing)?;
        let outcome = match self.operation {
            Operation::Create => unreachable!("handled upload creation"),
            Operation::Status => blobs
                .resumable_stage_status(id, token)
                .map(|offset| empty(StatusCode::OK, Some(offset))),
            Operation::Abort => blobs
                .abort_resumable_stage(id, token)
                .map(|()| empty(StatusCode::NO_CONTENT, None)),
            Operation::Finish => blobs.finish_resumable_stage(id, token).map(|staged| {
                json(
                    StatusCode::OK,
                    &serde_json::json!({
                        "staged_blob_id": staged.id().object_bytes(),
                        "byte_len": staged.byte_len(),
                        "sha256": staged.digest(),
                    }),
                )
            }),
            Operation::Append => {
                let offset = number(headers, OFFSET)?.ok_or_else(ProblemDetails::bad_request)?;
                let mut patch = match blobs.append_resumable_stage(
                    id,
                    token,
                    offset,
                    self.limits.max_patch_chunk_bytes,
                ) {
                    Ok(patch) => patch,
                    Err(denial) => return disclose(denial),
                };
                while let Some(frame) = body.next()? {
                    for bytes in frame.chunks(CHUNK_BYTES) {
                        if let Err(denial) = patch.write_chunk(bytes) {
                            return disclose(denial);
                        }
                    }
                }
                patch
                    .commit()
                    .map(|offset| empty(StatusCode::NO_CONTENT, Some(offset)))
            }
        };
        outcome.or_else(disclose)
    }
}

impl<S: ApplicationSchema, P: InstallableProgram<Schema = S>> WorthHttpRouterBuilder<S, P> {
    /// Mount the create, status, append, abort, and finish routes at `path`.
    ///
    /// POST creates an upload and returns `Location` and `Upload-Token`.
    /// An optional `Upload-Length` declares the final length. Send the token
    /// on subsequent requests. HEAD reports `Upload-Offset`. PATCH appends
    /// bytes at the supplied offset and returns the durably selected offset.
    /// DELETE aborts the upload. POST to `{Location}/finish` returns the
    /// `staged_blob_id` bytes, which decode via `StagedBlobId::from_bytes`.
    ///
    /// ```
    /// use worth_http::facade::{ResumableUploadLimits, WorthHttpRouter};
    /// use worth_query_host::InstallableProgram;
    ///
    /// fn routes<P: InstallableProgram>() {
    ///     let router = WorthHttpRouter::<P::Schema, P>::builder()
    ///         .mount_resumable_uploads("/uploads", ResumableUploadLimits::default())
    ///         .build()
    ///         .unwrap();
    /// #   let _ = router;
    /// }
    /// ```
    pub fn mount_resumable_uploads(mut self, path: &str, limits: ResumableUploadLimits) -> Self {
        if limits.max_patch_chunk_bytes == 0
            || limits.max_upload_bytes == 0
            || limits.ttl.is_zero()
            || u64::try_from(limits.ttl.as_nanos()).is_err()
        {
            self.error
                .get_or_insert(HttpRouteBuildError::InvalidUploadLimits);
        }
        let location = format!("{}/{{upload}}", path.trim_end_matches('/'));
        let finish = format!("{location}/finish");
        for (method, path, operation) in [
            (Method::POST, path, Operation::Create),
            (Method::HEAD, location.as_str(), Operation::Status),
            (Method::PATCH, location.as_str(), Operation::Append),
            (Method::DELETE, location.as_str(), Operation::Abort),
            (Method::POST, finish.as_str(), Operation::Finish),
        ] {
            self = self.push(
                method,
                path,
                RouteKind::StreamingRequest(Box::new(UploadRoute { limits, operation })),
            );
        }
        self
    }
}

fn number(headers: &HeaderMap, name: &str) -> Result<Option<u64>, ProblemDetails> {
    single(headers, name)?
        .map(|value| {
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(ProblemDetails::bad_request());
            }
            value.parse().map_err(|_| ProblemDetails::bad_request())
        })
        .transpose()
}

fn empty(status: StatusCode, offset: Option<u64>) -> HttpResponse {
    let mut response = Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Full::new(Bytes::new()))
        .expect("valid upload response");
    if let Some(offset) = offset {
        response
            .headers_mut()
            .insert(OFFSET, HeaderValue::from(offset));
    }
    response
}

fn refusal(
    denial: ResumableUploadDenial,
    disclosure: HttpDisclosurePosture,
) -> Result<HttpResponse, ProblemDetails> {
    use ResumableUploadDenial::*;
    match denial {
        Offset { current } | Incomplete { current } => {
            let mut response = ProblemDetails::conflict().into_response();
            response
                .headers_mut()
                .insert(OFFSET, HeaderValue::from(current));
            Ok(response)
        }
        TooLarge | Blob(BlobAccessDenial::StagingQuotaExceeded) => Err(ProblemDetails::too_large()),
        Busy => Err(ProblemDetails::conflict()),
        Blob(denial) => Err(ProblemDetails::from_summary(
            denial.user_summary(),
            disclosure,
        )),
    }
}
