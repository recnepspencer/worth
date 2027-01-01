use super::{download::download, multipart::Multipart, Payload, Reply, Route};
use crate::router::table::RouteEntry;
use crate::{
    codec::QueryParams,
    framing::{get, matches_media_type, Body, Head},
    Error, HttpLimits, WorthHttpRouter,
};
use aws_lc_rs::hmac;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use http::StatusCode;
use std::sync::Arc;
use worth_id::Domain;
use worth_query_decl::lowering::{
    decode_admitted, encode_column, Action, BlobSlot, Declares, DecodeBudget, Derivation, Entity,
    FieldRef, WorthAction, WorthEntity, WritableField, WritesField,
};
use worth_query_decl::{EntityRef, WorthEmptyAction, WorthProgram};
use worth_query_host::{BlobUpload, BranchId, Session, StagedBlobId};
use zeroize::Zeroizing;

type Resolve<E> = dyn Fn(&QueryParams) -> Result<(BranchId, EntityRef<E>), Error> + Send + Sync;

/// Fixed destinations take null params. An application-defined resolver
/// can serve arbitrary params but is opaque to client generation.
pub enum BlobTarget<E> {
    Fixed(BranchId, EntityRef<E>),
    Custom(Box<Resolve<E>>),
}

impl<E> BlobTarget<E> {
    fn resolve(&self, params: &QueryParams) -> Result<(BranchId, EntityRef<E>), Error> {
        match self {
            Self::Fixed(branch, id) if params.0.is_null() => Ok((*branch, *id)),
            Self::Fixed(..) => Err(Error::Invalid),
            Self::Custom(resolve) => resolve(params),
        }
    }
}

impl<P: WorthProgram> WorthHttpRouter<P> {
    /// GET a disclosed file, POST one multipart file, or create, inspect
    /// and append to a resumable upload. Keep the route signing key
    /// stable across restarts. The host independently checks custody.
    pub fn blob<A, E, F, I: 'static>(
        &mut self,
        path: &'static str,
        target: BlobTarget<E>,
        field: FieldRef<E, F, I>,
        key: [u8; 32],
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + WorthEmptyAction
            + WritesField<E, I>,
        E: WorthEntity + WritableField<I, A> + 'static,
        F: BlobSlot + 'static,
    {
        let route = Destination {
            key: hmac::Key::new(hmac::HMAC_SHA256, Zeroizing::new(key).as_ref()),
            binding: Derivation::new(Domain::HttpRequest)
                .framed(b"upload-v1")
                .framed(path.as_bytes())
                .framed(A::ACTION.name().as_bytes())
                .framed(E::ROW_NAME.as_bytes())
                .framed(field.name().as_bytes())
                .fixed(&field.position().to_le_bytes())
                .finish(),
        };
        self.insert(
            path,
            RouteEntry::Field(Route::Blob(
                matches!(target, BlobTarget::Fixed(..)).then_some(field.name()),
                Box::new(move |session, head, params, limits| {
                    let destination = target.resolve(params)?;
                    route.begin::<P, A, E, F, I>(session, destination, field, head, limits)
                }),
            )),
        )
    }
}

struct Destination {
    key: hmac::Key,
    binding: [u8; 32],
}

impl Destination {
    fn begin<P, A, E, F, I: 'static>(
        &self,
        session: Session<P>,
        (branch, id): (BranchId, EntityRef<E>),
        field: FieldRef<E, F, I>,
        head: &Head,
        limits: HttpLimits,
    ) -> Result<Payload, Error>
    where
        P: WorthProgram + Declares<Entity, E> + Declares<Action, A>,
        A: WorthAction<Basis = worth_query_decl::lowering::Latest>
            + WorthEmptyAction
            + WritesField<E, I>,
        E: WorthEntity + WritableField<I, A> + 'static,
        F: BlobSlot + 'static,
    {
        if branch != session.current_branch()? {
            session
                .branches()
                .switch(branch)
                .map_err(|_| Error::Missing)?;
        }
        if !head.post() && !head.headers.contains_key("upload-token") {
            let reader = session
                .open_blob(id, field)
                .map_err(|_| Error::Missing)?
                .ok_or(Error::Missing)?;
            return download(reader, &head.headers).map(Payload::Ready);
        }
        let binding = Derivation::new(Domain::HttpRequest)
            .fixed(&self.binding)
            .u64(branch.get())
            .fixed(&session.principal().to_le_bytes())
            .fixed(&id.id().to_le_bytes())
            .finish();
        let ticket = Ticket {
            binding,
            key: &self.key,
        };
        receive(
            head,
            limits,
            ticket,
            field.name(),
            session,
            move |session, staged| {
                session
                    .attach_blob::<A, E, F, I>(id, field, staged)
                    .map_err(Error::from)
            },
        )
    }
}

// The MAC binds an opaque host lookup key (including home and deadline)
// to one route, principal, row and declared field. No upload table here.
struct Ticket<'a> {
    binding: [u8; 32],
    key: &'a hmac::Key,
}

impl Ticket<'_> {
    fn message(&self, lease: &[u8]) -> [u8; 32] {
        Derivation::new(Domain::HttpRequest)
            .fixed(&self.binding)
            .framed(lease)
            .finish()
    }

    fn encode(&self, lease: StagedBlobId) -> Result<String, Error> {
        let mut bytes = encode_column(&lease)
            .map_err(|_| Error::Encoding)?
            .into_vec();
        let tag = hmac::sign(self.key, &self.message(&bytes));
        bytes.extend_from_slice(tag.as_ref());
        Ok(BASE.encode(bytes))
    }

    fn decode(&self, token: &str) -> Result<StagedBlobId, Error> {
        let bytes = BASE.decode(token).map_err(|_| Error::Missing)?;
        let (lease, tag) = bytes.split_last_chunk::<32>().ok_or(Error::Missing)?;
        hmac::verify(self.key, &self.message(lease), tag).map_err(|_| Error::Missing)?;
        decode_admitted(lease, DecodeBudget::STORED).map_err(|_| Error::Missing)
    }
}

fn receive<P: WorthProgram>(
    head: &Head,
    limits: HttpLimits,
    ticket: Ticket<'_>,
    field: &'static str,
    session: Session<P>,
    attach: impl Fn(&Session<P>, StagedBlobId) -> Result<(), Error> + Send + 'static,
) -> Result<Payload, Error> {
    let headers = &head.headers;
    let token = get(headers, "upload-token")?;
    let offset = get(headers, "upload-offset")?;
    let op = get(headers, "upload-operation")?;
    let media = get(headers, "content-type")?;
    if headers.contains_key("if-match")
        || headers.contains_key("if-none-match")
        || headers.contains_key("range")
    {
        return Err(Error::Invalid);
    }
    let session = Arc::new(session);
    let (writer, form, complete) = match (head.post(), op, token, offset) {
        (true, Some("create"), None, None) if matches!(head.body, Body::Fixed(0)) => {
            let mut writer = session.upload_blob()?;
            if writer.flush().is_err() {
                drop(writer.abort());
                return Err(Error::Transport);
            }
            let token = ticket.encode(writer.lease())?;
            return Ok(Payload::Ready(Reply::empty(
                StatusCode::CREATED,
                format!(
                    "Upload-Token: {token}\r\nUpload-Offset: {}\r\n",
                    writer.durable_len()
                ),
            )));
        }
        (false, None, Some(token), None) => {
            let offset =
                BlobUpload::offset(&session, ticket.decode(token)?).map_err(lease_error)?;
            return Ok(Payload::Ready(ack(offset)));
        }
        (true, Some("append" | "finish"), Some(token), Some(offset)) => {
            if !offset.bytes().all(|c| c.is_ascii_digit())
                || media.is_some_and(|m| !matches_media_type(m, "application/octet-stream"))
            {
                return Err(Error::Invalid);
            }
            let offset: u64 = offset.parse().map_err(|_| Error::Invalid)?;
            let id = ticket.decode(token)?;
            if offset != BlobUpload::offset(&session, id).map_err(lease_error)? {
                return Err(Error::Offset);
            }
            // Another request may have advanced the log since the probe.
            let writer = BlobUpload::resume(&session, id).map_err(lease_error)?;
            if offset != writer.durable_len() {
                return Err(Error::Offset);
            }
            (Some(writer), None, op == Some("finish"))
        }
        (true, None, None, None) => {
            let owner = session.clone();
            let form = Multipart::new(media.ok_or(Error::Invalid)?, field, limits, move || {
                Ok(owner.upload_blob()?)
            })?;
            (None, Some(form), true)
        }
        _ => return Err(Error::Invalid),
    };
    let prefix = usize::try_from(writer.as_ref().map_or(0, BlobUpload::durable_len))
        .map_err(|_| Error::TooLarge)?;
    let remaining = limits
        .max_upload_bytes
        .checked_sub(prefix)
        .ok_or(Error::TooLarge)?;
    head.body.check_limit(remaining)?;
    Ok(Payload::Upload(Box::new(Upload {
        writer,
        form,
        remaining,
        complete,
        publish: Box::new(move |writer| {
            let lease = writer.lease();
            let result = writer
                .commit()
                .map_err(|error| {
                    if error.is_indeterminate() {
                        Error::Indeterminate
                    } else {
                        Error::Transport
                    }
                })
                .and_then(|staged| attach(&session, staged));
            if result.is_err() && !matches!(result, Err(Error::Indeterminate)) {
                drop(BlobUpload::abort_staged(&session, lease));
            }
            result
        }),
    })))
}

fn lease_error(error: worth_query_host::Error) -> Error {
    let spec = error.spec();
    if !spec.s8_oracle_safe || !spec.retryable {
        Error::Missing
    } else if spec.http_status == 503 {
        Error::Host(error)
    } else {
        Error::Busy
    }
}

fn ack(offset: u64) -> Reply {
    Reply::empty(
        StatusCode::NO_CONTENT,
        format!("Upload-Offset: {offset}\r\n"),
    )
}

pub(crate) struct Upload {
    writer: Option<BlobUpload>,
    form: Option<Multipart>,
    pub remaining: usize,
    complete: bool,
    publish: Box<dyn Fn(BlobUpload) -> Result<(), Error> + Send>,
}

impl Upload {
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        match &mut self.form {
            Some(form) => form.push(bytes, &mut self.writer),
            None => self
                .writer
                .as_mut()
                .ok_or(Error::Transport)?
                .push(bytes)
                .map_err(|_| Error::Transport),
        }
    }

    pub fn ready(&mut self, verified_chunk: &mut bool) -> Result<bool, Error> {
        if !self.complete || self.form.is_some() {
            return Ok(true);
        }
        let writer = self.writer.as_mut().ok_or(Error::Transport)?;
        *verified_chunk = writer.durable_len() != 0;
        writer.prepare_commit().map_err(|_| Error::Transport)
    }

    pub fn finish(mut self) -> Result<Reply, Error> {
        if let Some(form) = &self.form {
            form.finish()?;
        }
        let mut writer = self.writer.take().ok_or(Error::Transport)?;
        if self.complete {
            (self.publish)(writer)?;
            Ok(Reply::committed())
        } else {
            writer.flush().map_err(|_| Error::Transport)?;
            Ok(ack(writer.durable_len()))
        }
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // Resumable writers instead park whole chunks on disconnect.
        if self.form.is_some()
            && let Some(writer) = self.writer.take()
        {
            drop(writer.abort());
        }
    }
}
