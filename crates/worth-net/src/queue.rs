//! Stream 1 carries the projection. Blob streams start at 2. Control
//! bypasses credit and a reserved live slot survives a full blob window.
use crate::{wire, Error, WorthFrame, LIVE, MAX_FRAME_BYTES};
use std::collections::VecDeque;

const MAX_BLOBS: usize = 6;
const MAX_STREAMS: usize = 16;
#[derive(Default)]
pub(crate) struct Queue {
    live: Option<Vec<u8>>,
    blobs: VecDeque<(u32, Vec<u8>)>,
    credit: Vec<(u32, u16)>,
    ack: Option<Vec<u8>>,
    control: Option<Vec<u8>>,
    live_credit: u16,
}
impl Queue {
    pub fn has_credit(&self) -> bool {
        self.live_credit != 0 || !self.credit.is_empty()
    }
    pub fn grant(&mut self, stream: u32, n: u16) -> Result<(), Error> {
        if stream == 0 || n == 0 {
            return Err(Error::Invalid);
        }
        if stream == LIVE {
            self.live_credit = self.live_credit.saturating_add(n);
        } else if let Some((_, c)) = self.credit.iter_mut().find(|(id, _)| *id == stream) {
            *c = c.saturating_add(n);
        } else if self.credit.len() < MAX_STREAMS {
            self.credit.push((stream, n))
        } else {
            return Err(Error::Busy);
        }
        Ok(())
    }
    pub fn blob(&mut self, stream: u32, chunk: &[u8]) -> Result<(), Error> {
        if stream <= LIVE {
            return Err(Error::Invalid);
        }
        if chunk.len() > MAX_FRAME_BYTES - 8 {
            return Err(Error::TooLarge);
        }
        if self.blobs.len() >= MAX_BLOBS {
            return Err(Error::Busy);
        }
        let payload = [stream.to_be_bytes().as_slice(), chunk].concat();
        let bytes = wire::encode(&WorthFrame::BlobChunk(payload.into()))?;
        self.blobs.push_back((stream, bytes));
        Ok(())
    }
    pub fn live(&mut self, frame: WorthFrame) -> Result<(), Error> {
        self.live = Some(wire::encode(&frame)?);
        Ok(())
    }
    pub fn stalled(&self) -> bool {
        self.live.is_some()
    }
    pub fn ack(&mut self, sequence: u64) -> Result<(), Error> {
        self.ack = Some(wire::encode(&WorthFrame::Ack {
            stream: LIVE,
            sequence,
        })?);
        Ok(())
    }
    pub fn reply(&mut self, bytes: Vec<u8>) -> Result<(), Error> {
        if self.control.is_some() {
            return Err(Error::Busy);
        }
        self.control = Some(bytes);
        Ok(())
    }
    pub fn terminal(&mut self, frame: WorthFrame) -> Result<(), Error> {
        *self = Self {
            control: Some(wire::encode(&frame)?),
            ..Self::default()
        };
        Ok(())
    }
    pub fn queued(&self) -> (usize, usize) {
        self.control
            .iter()
            .chain(self.ack.iter())
            .chain(self.live.iter())
            .chain(self.blobs.iter().map(|(_, b)| b))
            .fold((0, 0), |(n, len), v| (n + 1, len + v.len()))
    }
    fn ready_blob(&self) -> Option<(usize, usize)> {
        self.blobs.iter().enumerate().find_map(|(i, (stream, _))| {
            self.credit
                .iter()
                .position(|(id, n)| id == stream && *n > 0)
                .map(|j| (i, j))
        })
    }
    pub fn ready(&self) -> bool {
        self.control.is_some()
            || self.ack.is_some()
            || (self.live_credit > 0 && self.live.is_some())
            || self.ready_blob().is_some()
    }
    pub fn take(&mut self) -> Option<Vec<u8>> {
        if let Some(control) = self.control.take() {
            return Some(control);
        }
        if self.live_credit > 0
            && let Some(data) = self.live.take()
        {
            self.live_credit -= 1;
            return Some(data);
        }
        if let Some(ack) = self.ack.take() {
            return Some(ack);
        }
        let (i, j) = self.ready_blob()?;
        let (_, c) = self.credit.get_mut(j)?;
        *c -= 1;
        if *c == 0 {
            self.credit.swap_remove(j);
        }
        let (_, bytes) = self.blobs.remove(i)?;
        if self.blobs.is_empty() {
            self.blobs = VecDeque::new();
        }
        Some(bytes)
    }
}
