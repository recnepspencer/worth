//! The payload digest fed one logical chunk at a time, so a coded frame's
//! expansion is proved without ever being buffered whole.
//!
//! It accepts exactly the field grammar of the slice digest: one top-level
//! map of the three named fields, each value walked with the same token
//! widths, children bound and 1024-deep stack as the borrowed cursor, and no
//! table references or trailing bytes. Each field's leaf is the SHA-256 of
//! its value bytes. O(payload) work; O(nesting depth) memory.
//!
//! The digest binds only the leaves, so it also records whether the outer
//! framing is exactly the canonical encoder's: a fixmap of three, then each
//! field name as a fixstr key in field order.
use super::RelationalCanonicalCommitArtifactDigest as Digest;
use super::RelationalCanonicalCommitArtifactDigestOwnerPort as _;
use crate::durability::canonical_commit_artifact::frame_refusal::RelationalCanonicalCommitArtifactFrameRefusal as Refusal;
use sha2::{Digest as _, Sha256};

const FIELDS: [&[u8]; 3] = [b"position", b"canonical", b"original_inputs"];
const LONGEST_FIELD: usize = 15;
const MAX_DEPTH: usize = 1024;
const SHAPE: Refusal = Refusal::InvalidPayloadShape;

pub struct StreamingPayloadDigest {
    position: u64,
    commit: u64,
    declared: u64,
    consumed: u64,
    header: [u8; 5],
    header_len: usize,
    payload: u64,
    children: u64,
    stage: Stage,
    fields_left: u64,
    name: [u8; LONGEST_FIELD],
    name_len: usize,
    field: usize,
    seen: u8,
    framing: bool,
    value: Sha256,
    depth: Vec<u64>,
    leaves: [[u8; 32]; 3],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Map,
    Name,
    Value,
    Done,
}

impl StreamingPayloadDigest {
    /// `declared` is the payload's recorded logical length. Every children
    /// count and scalar length is bounded by the bytes it leaves, as the
    /// slice walker bounds them against its whole input.
    pub fn new(position: u64, commit: u64, declared: u64) -> Self {
        Self {
            position,
            commit,
            declared,
            consumed: 0,
            header: [0; 5],
            header_len: 0,
            payload: 0,
            children: 0,
            stage: Stage::Map,
            fields_left: 0,
            name: [0; LONGEST_FIELD],
            name_len: 0,
            field: 0,
            seen: 0,
            framing: true,
            value: Sha256::new(),
            depth: Vec::new(),
            leaves: [[0; 32]; 3],
        }
    }

    pub fn update(&mut self, mut bytes: &[u8]) -> Result<(), Refusal> {
        if self.declared - self.consumed < bytes.len() as u64 {
            return Err(SHAPE);
        }
        while let Some((&marker, rest)) = bytes.split_first() {
            if self.stage == Stage::Done {
                return Err(SHAPE);
            }
            if self.payload > 0 {
                let take =
                    usize::try_from(self.payload).map_or(bytes.len(), |n| n.min(bytes.len()));
                let (data, rest) = bytes.split_at(take);
                self.absorb_payload(data);
                self.consumed += take as u64;
                self.payload -= take as u64;
                bytes = rest;
                if self.payload == 0 {
                    self.end_token()?;
                }
                continue;
            }
            bytes = rest;
            self.consumed += 1;
            if self.stage == Stage::Value {
                self.value.update([marker]);
            }
            self.header[self.header_len] = marker;
            self.header_len += 1;
            if self.header_len < header_width(self.header[0])? {
                continue;
            }
            let (payload, children) = classify(&self.header[..self.header_len]);
            self.header_len = 0;
            self.begin_token(payload, children)?;
            if self.payload == 0 {
                self.end_token()?;
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<Digest, Refusal> {
        if self.stage != Stage::Done || self.seen != 0b111 || self.consumed != self.declared {
            return Err(SHAPE);
        }
        Ok(Digest::from_leaves(
            self.position,
            self.commit,
            self.leaves[0],
            self.leaves[1],
            self.leaves[2],
        ))
    }

    /// Whether the outer map and its keys are byte-for-byte the canonical
    /// `[0x83, fixstr "position", .., fixstr "canonical", .., fixstr
    /// "original_inputs", ..]` framing. Meaningful once [`Self::finish`]
    /// succeeds; admission must require it, as readmission's canonical
    /// re-encoding refuses any other framing of the same leaves.
    pub fn is_canonical_framing(&self) -> bool {
        self.framing
    }

    fn absorb_payload(&mut self, data: &[u8]) {
        match self.stage {
            Stage::Value => self.value.update(data),
            Stage::Name => {
                self.name[self.name_len..self.name_len + data.len()].copy_from_slice(data);
                self.name_len += data.len();
            }
            Stage::Map | Stage::Done => {}
        }
    }

    fn begin_token(&mut self, payload: u64, children: u64) -> Result<(), Refusal> {
        let remaining = self.declared - self.consumed;
        if payload > remaining || children > remaining {
            return Err(SHAPE);
        }
        match (self.stage, self.header[0]) {
            (Stage::Map, 0x80..=0x8f | 0xde | 0xdf) => {
                self.framing &= self.header[0] == 0x83;
                self.fields_left = children / 2;
            }
            (Stage::Name, 0xa0..=0xbf | 0xd9..=0xdb) if payload <= LONGEST_FIELD as u64 => {
                let next = FIELDS.get(self.seen.count_ones() as usize);
                self.framing &= next.is_some_and(|name| self.header[0] == 0xa0 | name.len() as u8);
                self.name_len = 0;
            }
            (Stage::Value, _) => *self.depth.last_mut().ok_or(SHAPE)? -= 1,
            _ => return Err(SHAPE),
        }
        self.payload = payload;
        self.children = children;
        Ok(())
    }

    fn end_token(&mut self) -> Result<(), Refusal> {
        match self.stage {
            Stage::Map => self.next_field(),
            Stage::Name => {
                let name = &self.name[..self.name_len];
                let field = FIELDS
                    .iter()
                    .position(|known| *known == name)
                    .ok_or(SHAPE)?;
                if self.seen & (1 << field) != 0 {
                    return Err(SHAPE);
                }
                self.framing &= field == self.seen.count_ones() as usize;
                self.seen |= 1 << field;
                self.field = field;
                self.value = Sha256::new();
                self.depth.clear();
                self.depth.push(1);
                self.stage = Stage::Value;
            }
            Stage::Value => {
                if self.children != 0 {
                    if self.depth.len() == MAX_DEPTH {
                        return Err(SHAPE);
                    }
                    self.depth.push(self.children);
                }
                while self.depth.last() == Some(&0) {
                    self.depth.pop();
                }
                if self.depth.is_empty() {
                    self.leaves[self.field] = std::mem::take(&mut self.value).finalize().into();
                    self.fields_left -= 1;
                    self.next_field();
                }
            }
            Stage::Done => return Err(SHAPE),
        }
        Ok(())
    }

    fn next_field(&mut self) {
        self.stage = if self.fields_left == 0 {
            Stage::Done
        } else {
            Stage::Name
        };
    }
}

/// Marker plus big-endian length bytes. A table reference is never logical.
fn header_width(marker: u8) -> Result<usize, Refusal> {
    Ok(match marker {
        0xc1 => return Err(SHAPE),
        0xc4 | 0xc7 | 0xd9 => 2,
        0xc5 | 0xc8 | 0xda | 0xdc | 0xde => 3,
        0xc6 | 0xc9 | 0xdb | 0xdd | 0xdf => 5,
        _ => 1,
    })
}

/// The data bytes following a complete header, and its member values.
fn classify(header: &[u8]) -> (u64, u64) {
    let length = header[1..]
        .iter()
        .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte));
    let marker = header[0];
    match marker {
        0x80..=0x8f => (0, 2 * u64::from(marker & 15)),
        0x90..=0x9f => (0, u64::from(marker & 15)),
        0xa0..=0xbf => (u64::from(marker & 31), 0),
        0xcc | 0xd0 => (1, 0),
        0xcd | 0xd1 => (2, 0),
        0xca | 0xce | 0xd2 => (4, 0),
        0xcb | 0xcf | 0xd3 => (8, 0),
        0xd4..=0xd8 => ((1 << (marker - 0xd4)) + 1, 0),
        0xc4..=0xc6 | 0xd9..=0xdb => (length, 0),
        0xc7..=0xc9 => (length + 1, 0),
        0xdc | 0xdd => (0, length),
        0xde | 0xdf => (0, 2 * length),
        _ => (0, 0),
    }
}

#[cfg(test)]
mod tests;
