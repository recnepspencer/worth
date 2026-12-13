//! Typed field mounts share the normal HTTP admission and message framing.
mod download;
mod multipart;
mod secret;
mod upload;
pub use upload::BlobTarget;

use crate::{framing::Head, Error, HttpLimits};
use bytes::Bytes;
use http::StatusCode;
use serde_json::Value;
use std::io::Take;
use worth_query_host::{Acted, BlobReader, Session};
use zeroize::Zeroizing;

fn check_commit<T>(outcome: Acted<T>) -> Result<(), Error> {
    match outcome {
        Acted::Executed(..) | Acted::Replayed { .. } => Ok(()),
        Acted::InFlight => Err(Error::InFlight),
        Acted::Conflict => Err(Error::Conflict),
        Acted::Withheld => Err(worth_query_host::Error::ReleaseUnavailable.into()),
        Acted::Indeterminate(_) => Err(Error::Indeterminate),
    }
}

pub(crate) enum Route<P> {
    Blob(Option<&'static str>, Box<Begin<P>>),
    Secret(Box<Begin<P>>),
}

type Begin<P> =
    dyn Fn(Session<P>, &Head, &Value, HttpLimits) -> Result<Payload, Error> + Send + Sync;

pub(crate) enum Payload {
    Ready(Reply),
    Upload(Box<upload::Upload>),
    Secret(
        Zeroizing<Vec<u8>>,
        Box<dyn FnOnce(&[u8]) -> Result<Reply, Error> + Send>,
    ),
}

impl Payload {
    pub fn finish(self) -> Result<Reply, Error> {
        match self {
            Self::Ready(reply) => Ok(reply),
            Self::Upload(upload) => upload.finish(),
            Self::Secret(body, handle) => handle(&body),
        }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Result<(), Error> {
        match self {
            Self::Secret(buf, _) => buf.extend_from_slice(bytes),
            Self::Ready(_) => return Err(Error::Invalid),
            Self::Upload(upload) => return upload.push(bytes),
        }
        Ok(())
    }
}

pub(crate) struct Reply {
    status: StatusCode,
    headers: String,
    pub data: Data,
}

pub(crate) enum Data {
    Empty,
    Secret(Bytes),
    Blob(Take<BlobReader>),
}

impl Reply {
    fn empty(status: StatusCode, headers: String) -> Self {
        Self {
            status,
            headers,
            data: Data::Empty,
        }
    }

    fn committed() -> Self {
        Self::empty(StatusCode::NO_CONTENT, String::new())
    }

    pub fn head(&self, close: bool) -> Bytes {
        let connection = if close { "Connection: close\r\n" } else { "" };
        let length = match &self.data {
            Data::Empty
                if matches!(
                    self.status,
                    StatusCode::NOT_MODIFIED | StatusCode::NO_CONTENT
                ) =>
            {
                String::new()
            }
            Data::Empty => "Content-Length: 0\r\n".to_owned(),
            Data::Secret(bytes) => format!(
                "Content-Type: application/octet-stream\r\nContent-Length: {}\r\n",
                bytes.len()
            ),
            Data::Blob(reader) => format!(
                "Content-Type: application/octet-stream\r\nContent-Length: {}\r\n",
                reader.limit()
            ),
        };
        Bytes::from(format!(
            "HTTP/1.1 {}\r\nCache-Control: private, no-store\r\n{connection}{}{length}\r\n",
            self.status, self.headers
        ))
    }
}
