//! The inline page a WAL-first commit staged, carried into the next commit's
//! tail load as that page's admission.
//!
//! Data admission accepted the page's bytes only after `inspect_inline_page`
//! and the page-identity check that resident inline-page validation runs; the
//! WAL stamp verified and resealed them and its basis hashed the result; the
//! staged resident copy is byte-exact. A resident frame at the same page and
//! coordinate whose bytes equal the carried bytes is therefore that validated
//! page: it projects exactly as a fresh validation would, with the SHA-256 the
//! basis already computed. Other bytes, another page or another coordinate
//! are refused and take ordinary resident admission. Nothing here reads
//! media, so a cold reload is admitted only by byte equality with the page
//! that was proved (`specs/lean/carried_tail_admission`).

use worth_store_physical_format::{PageGenerationCell, RecordFrameCoordinate};

use super::load::ResidentAdmissionContext;
use super::page::{project_inline_page, ResidentInlinePageProjection};
use crate::physical_runtime::durability::{PhysicalDataFrameSubject, WalBoundPhysicalDataFrame};

pub(in crate::physical_runtime) struct CarriedInlinePageAdmission {
    page: PageGenerationCell,
    coordinate: RecordFrameCoordinate,
    bytes: Vec<u8>,
    encoded_digest: [u8; 32],
}

/// A carried page's projection and its bytes, which equal the resident frame.
pub(in crate::physical_runtime) struct CarriedInlinePageProjection {
    pub(in crate::physical_runtime) projection: ResidentInlinePageProjection,
    pub(in crate::physical_runtime) bytes: Vec<u8>,
}

impl CarriedInlinePageAdmission {
    /// The last inline page among a WAL-bound member's frames: the page its
    /// inline tail names when the member placed inline records. Extent chunks
    /// carry nothing, and a page that cannot be allocated is not carried.
    pub(in crate::physical_runtime) fn from_last_inline_page(
        frames: &[WalBoundPhysicalDataFrame],
    ) -> Option<Self> {
        let (frame, page) = frames.iter().rev().find_map(|frame| {
            let PhysicalDataFrameSubject::InlinePage(page) = frame.basis().target().subject()
            else {
                return None;
            };
            Some((frame, page))
        })?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(frame.bytes().len()).ok()?;
        bytes.extend_from_slice(frame.bytes());
        Some(Self {
            page,
            coordinate: frame.basis().target().coordinate(),
            bytes,
            encoded_digest: frame.basis().resulting_payload_digest(),
        })
    }

    /// Admits `resident` only for a live serving incarnation and only when it
    /// is exactly the carried page at `page` and `coordinate`; `None` sends
    /// the caller to ordinary admission.
    pub(in crate::physical_runtime) fn admit_exact(
        self,
        context: &ResidentAdmissionContext<'_>,
        resident: &[u8],
        page: PageGenerationCell,
        coordinate: RecordFrameCoordinate,
    ) -> Option<CarriedInlinePageProjection> {
        if self.page != page || self.coordinate != coordinate || self.bytes != resident {
            return None;
        }
        context.require_live().ok()?;
        let encoded_digest = self.encoded_digest;
        let projection =
            project_inline_page(&self.bytes, Some(page), coordinate, |_| encoded_digest).ok()?;
        Some(CarriedInlinePageProjection {
            projection,
            bytes: self.bytes,
        })
    }
}

#[cfg(test)]
#[path = "carried_page/tests.rs"]
mod tests;
