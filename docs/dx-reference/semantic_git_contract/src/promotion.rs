//! Cross-Home promotion settlement and recovery.

use crate::ProductRevision;
use std::convert::Infallible;

/// The destination's identity for one promotion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PromotionKey(pub(crate) [u8; 32]);

/// A promotion the destination confirmed.
pub struct PromotionSettlement {
    issued: Infallible,
}

impl PromotionSettlement {
    pub fn settled_revision(&self) -> ProductRevision {
        match self.issued {}
    }
}

/// What the destination recorded for a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromotionFate {
    Settled(ProductRevision),
    NotCommitted,
}
