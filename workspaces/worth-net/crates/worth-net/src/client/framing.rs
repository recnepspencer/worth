use bytes::{Buf, Bytes, BytesMut};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use tokio::time::{timeout_at, Instant};

use super::WorthNetClientError;
use crate::wire::{LENGTH_BYTES, MAX_PAYLOAD_BYTES};

/// Reads length-prefixed RPC messages independently of HTTP/2 frame boundaries.
pub struct FramedRpcResponse {
    incoming: Option<Incoming>,
    chunk: Bytes,
    partial: BytesMut,
    payload_bytes: Option<usize>,
}

impl FramedRpcResponse {
    pub(super) fn new(incoming: Incoming) -> Self {
        Self {
            incoming: Some(incoming),
            chunk: Bytes::new(),
            partial: BytesMut::new(),
            payload_bytes: None,
        }
    }

    /// Read a message by the deadline. Any error closes this RPC stream.
    pub async fn next_frame(
        &mut self,
        deadline: Instant,
    ) -> Result<Option<Bytes>, WorthNetClientError> {
        let result = timeout_at(deadline, self.read_frame())
            .await
            .unwrap_or(Err(WorthNetClientError::Deadline));
        if result.is_err() {
            self.incoming = None;
            self.chunk = Bytes::new();
            self.partial = BytesMut::new();
            self.payload_bytes = None;
        }
        result
    }

    async fn read_frame(&mut self) -> Result<Option<Bytes>, WorthNetClientError> {
        loop {
            let target_len = self.payload_bytes.unwrap_or(LENGTH_BYTES);
            let copied = (target_len - self.partial.len()).min(self.chunk.len());
            self.partial.extend_from_slice(&self.chunk[..copied]);
            self.chunk.advance(copied);
            if self.partial.len() == target_len {
                if self.payload_bytes.take().is_some() {
                    return Ok(Some(self.partial.split().freeze()));
                }
                let length = self.partial.get_u32() as usize;
                if length > MAX_PAYLOAD_BYTES {
                    return Err(WorthNetClientError::FrameTooLarge);
                }
                self.payload_bytes = Some(length);
            } else if !self.read_chunk().await? {
                return if self.partial.is_empty() && self.payload_bytes.is_none() {
                    Ok(None)
                } else {
                    Err(WorthNetClientError::TruncatedFrame)
                };
            }
        }
    }

    async fn read_chunk(&mut self) -> Result<bool, WorthNetClientError> {
        let Some(incoming) = self.incoming.as_mut() else {
            return Ok(false);
        };
        while let Some(frame) = incoming.frame().await {
            if let Ok(data) = frame?.into_data() {
                self.chunk = data;
                return Ok(true);
            }
        }
        self.incoming = None;
        Ok(false)
    }
}
