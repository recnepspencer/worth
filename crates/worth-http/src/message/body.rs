//! Bodies: a response is one buffer or a channel of frames a producer
//! task feeds (a live stream or a ranged download); a request body is
//! read whole only up to the route's bound.

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::{Bytes, BytesMut};
use http_body::{Body, Frame, SizeHint};
use http_body_util::BodyExt;
use tokio::sync::mpsc;

use crate::problem::ProblemKind;

/// What a response carries.
pub(crate) enum ResponseBody {
    Full(Option<Bytes>),
    /// Frames a producer task sends; the body ends when it drops its sender.
    Channel(mpsc::Receiver<Bytes>),
}

impl Body for ResponseBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Self::Full(bytes) => Poll::Ready(bytes.take().map(|b| Ok(Frame::data(b)))),
            Self::Channel(frames) => frames
                .poll_recv(cx)
                .map(|frame| frame.map(|b| Ok(Frame::data(b)))),
        }
    }

    fn is_end_stream(&self) -> bool {
        matches!(self, Self::Full(None))
    }

    fn size_hint(&self) -> SizeHint {
        match self {
            Self::Full(Some(bytes)) => {
                SizeHint::with_exact(u64::try_from(bytes.len()).unwrap_or(u64::MAX))
            }
            Self::Full(None) => SizeHint::with_exact(0),
            Self::Channel(_) => SizeHint::default(),
        }
    }
}

/// Reads `body` whole, refusing it once it exceeds `limit` bytes.
pub(crate) async fn read_bounded<B>(mut body: B, limit: usize) -> Result<Bytes, ProblemKind>
where
    B: Body<Data = Bytes> + Unpin,
{
    let mut read = BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| ProblemKind::BadRequest)?;
        if let Ok(data) = frame.into_data() {
            if read.len().saturating_add(data.len()) > limit {
                return Err(ProblemKind::PayloadTooLarge);
            }
            read.extend_from_slice(&data);
        }
    }
    Ok(read.freeze())
}
