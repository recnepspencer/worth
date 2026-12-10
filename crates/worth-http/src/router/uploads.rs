//! The resumable upload protocol. A new upload takes a lease permit from
//! the gate and a staging lease in the principal's custody; between
//! requests it is parked, and each append takes it out, checks
//! `Upload-Offset` against the bytes the store holds, appends one bounded
//! body and parks it again. Only its uploader finds it: another
//! principal's lease answers `404` like an absent one. A commit seals the
//! blob and runs the family's finishing write in one batch.

use std::sync::Arc;

use http::header::LOCATION;
use http::{HeaderName, HeaderValue, StatusCode};
use hyper::body::Incoming;

use super::dispatch::{blocking, enter, host, refuse, Call, Reply};
use super::{UploadOp, UploadRoute};
use crate::admission::AdmissionKind;
use crate::blobs::Staged;
use crate::message::{read_bounded, HttpResponse, RouteRequest};
use crate::problem::{ProblemDetails, ProblemKind};

const UPLOAD_OFFSET: &str = "upload-offset";

fn offset_header(len: u64) -> (HeaderName, HeaderValue) {
    (
        HeaderName::from_static(UPLOAD_OFFSET),
        HeaderValue::from(len),
    )
}

fn not_found() -> ProblemDetails {
    ProblemKind::NotFound.into()
}

pub(super) async fn upload<P: 'static>(
    call: Call<P>,
    op: UploadOp,
    family: Arc<UploadRoute<P>>,
    body: Incoming,
) -> Reply {
    let Call {
        shared,
        head,
        selection,
        permit,
    } = call;
    let limit = match op {
        UploadOp::Begin | UploadOp::Append => shared.config.max_chunk,
        UploadOp::Abort | UploadOp::Commit => shared.config.max_body,
    };
    let body = match read_bounded(body, limit).await {
        Ok(body) => body,
        Err(kind) => return refuse(kind),
    };
    let request = RouteRequest::new(head, body);
    let lease = match op {
        UploadOp::Begin => None,
        UploadOp::Append | UploadOp::Abort | UploadOp::Commit => {
            match request.param("lease").and_then(|l| l.parse::<u64>().ok()) {
                Some(lease) => Some(lease),
                None => return refuse(not_found()),
            }
        }
    };
    let holding = match op {
        UploadOp::Begin => match shared.gate.admit(AdmissionKind::Lease) {
            Ok(holding) => Some(holding),
            Err(_) => return refuse(ProblemKind::Unavailable),
        },
        UploadOp::Append | UploadOp::Abort | UploadOp::Commit => None,
    };
    let done = blocking(move || {
        let session = enter(&shared.home, request.principal(), &selection)?;
        let principal = request.principal();
        let table = &family.table;
        let gate = &shared.gate;
        let lease = match (holding, lease) {
            (None, Some(lease)) => lease,
            (Some(holding), None) => {
                let writer = session.blobs().writer().map_err(|e| host(&e))?;
                let mut staged = Staged::new(writer, holding);
                staged.push(request.body()).map_err(|e| host(&e))?;
                let (id, len) = (staged.lease(), staged.len());
                if !table.park(gate, principal, staged) {
                    return Err(ProblemKind::Unavailable.into());
                }
                let location = HeaderValue::from_str(&format!("{}/{id}", request.path()))
                    .map_err(|_| ProblemDetails::from(ProblemKind::Internal))?;
                let (name, value) = offset_header(len);
                let created =
                    HttpResponse::new(StatusCode::CREATED).with_header(LOCATION, location);
                return Ok(created.with_header(name, value));
            }
            (Some(_), Some(_)) | (None, None) => return Err(ProblemKind::Internal.into()),
        };
        let mut staged = table.take(lease, principal).ok_or_else(not_found)?;
        match op {
            UploadOp::Begin => Err(ProblemKind::Internal.into()),
            UploadOp::Abort => {
                drop(staged);
                Ok(HttpResponse::no_content())
            }
            UploadOp::Append => {
                let offset = request
                    .header(UPLOAD_OFFSET)
                    .and_then(|o| o.parse::<u64>().ok());
                let (name, value) = offset_header(staged.len());
                if offset != Some(staged.len()) {
                    let conflict = HttpResponse::problem(
                        &ProblemDetails::new(ProblemKind::Conflict)
                            .with_detail("Upload-Offset is not the staged length"),
                    );
                    return match table.park(gate, principal, staged) {
                        true => Ok(conflict.with_header(name, value)),
                        false => Err(ProblemKind::Unavailable.into()),
                    };
                }
                staged.push(request.body()).map_err(|e| host(&e))?;
                let (name, value) = offset_header(staged.len());
                match table.park(gate, principal, staged) {
                    true => Ok(HttpResponse::no_content().with_header(name, value)),
                    false => Err(ProblemKind::Unavailable.into()),
                }
            }
            UploadOp::Commit => {
                let blob = staged.commit().map_err(|e| host(&e))?;
                let finish = family.finish.as_ref();
                let batch = session.batch().map_err(|e| host(&e))?;
                batch
                    .run(|w| finish(&request, w, blob))
                    .map(|(response, _)| response)
                    .map_err(|e| host(&e))
            }
        }
    })
    .await;
    drop(permit);
    match done {
        Ok(response) => response.into_http(),
        Err(problem) => refuse(problem),
    }
}
