//! Typed field mounts share the normal HTTP admission and message framing.
mod download;
mod multipart;
mod secret;
mod upload;
pub use upload::BlobTarget;

use crate::{codec::QueryParams, framing::Head, Error, HttpLimits};
use bytes::Bytes;
use http::StatusCode;
use std::io::Take;
use worth_query_decl::lowering::ProgramScope;
use worth_query_host::{BlobReader, Session};
use zeroize::Zeroizing;

pub(crate) enum Route<P: ProgramScope> {
    Blob(Option<&'static str>, Box<Begin<P>>),
    Secret(Box<Begin<P>>),
}

type Begin<P> =
    dyn Fn(Session<P>, &Head, &QueryParams, HttpLimits) -> Result<Payload, Error> + Send + Sync;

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
            Data::Secret(bytes) => octets(bytes.len()),
            Data::Blob(reader) => octets(reader.limit()),
        };
        Bytes::from(format!(
            "HTTP/1.1 {}\r\nCache-Control: private, no-store\r\n{connection}{}{length}\r\n",
            self.status, self.headers
        ))
    }
}

fn octets(length: impl std::fmt::Display) -> String {
    format!("Content-Type: application/octet-stream\r\nContent-Length: {length}\r\n")
}
