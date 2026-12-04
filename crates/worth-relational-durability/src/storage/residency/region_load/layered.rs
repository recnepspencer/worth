//! Sparse edits of cold `REG11` regions (Store M4.8b): sparse custody reads
//! the summary and only the head pages an edit touches, each page verified
//! against its roster content summary; a layered publication reseals those
//! pages, the summary, the history member and the touched chunk in memory
//! over the base's durable members, and its leaf's roster composes to the
//! same content digest a whole recapture would compute.
use super::*;

mod chunk_recipe;
mod chunk_reseal;
#[cfg(test)]
mod chunk_reseal_courts;
mod history_member;
mod page_edit;
mod page_kinds;
mod publication;
pub mod source;
mod sparse_read;
pub(super) use sparse_read::admit_page_content;

use worth_relational_storage::internal_port::storage::residency::cold_readmission::SparseRegionCodec;

/// The sparse half of the checkpoint region codec.
pub const SPARSE_REGION_CODEC: SparseRegionCodec = SparseRegionCodec {
    read: sparse_read::read,
    publish: publication::publish,
};
