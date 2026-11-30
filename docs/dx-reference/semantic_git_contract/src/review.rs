//! What a reviewer saw and the ability to settle it.

use crate::ReviewDigest;
use std::convert::Infallible;

/// An ability a protected branch can require of whoever settles a merge.
pub trait MergeAbility {}

pub struct ApproveMerge;

impl MergeAbility for ApproveMerge {}

/// The canonical content of one proposal at one revision.
pub struct ReviewPacket {
    issued: Infallible,
}

impl ReviewPacket {
    pub fn digest(&self) -> ReviewDigest {
        match self.issued {}
    }
}
