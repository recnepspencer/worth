//! The revocation bus: an identity home signs a delta of its live
//! revocations into its [`RevocationWatermark`](crate::RevocationWatermark) query, and App Homes
//! follow it over `worth-net`'s PQ-mTLS projection stream into a
//! [`FederatedRevocationCache`] that fails closed once it is stale.
mod cache;
mod delta;

pub use cache::{FederatedRevocationCache, RevocationHealth, RevocationPolicy};
pub use delta::{PrincipalCutoff, RevocationDelta, SignedRevocationDelta};

use crate::Error;
use std::time::Duration;
use worth_net::{ProjectionValue, Scalar, WorthFrame};
use worth_query_decl::Timestamp;

/// The longest an identity home goes between watermarks with nothing new
/// to tell; a cache's `max_staleness` must exceed it.
pub const PUBLISH_INTERVAL: Duration = Duration::from_secs(10);

impl FederatedRevocationCache {
    /// Applies the newest delta `frame` carries, as a client following
    /// [`watermark_stream`](crate::watermark_stream) receives it. `Ok(None)` when it carries none;
    /// a refused delta is an error and changes nothing.
    pub fn apply_frame(
        &self,
        frame: &WorthFrame,
        now: Timestamp,
    ) -> Result<Option<RevocationHealth>, Error> {
        let rows = match frame {
            WorthFrame::Reset {
                page: ProjectionValue::Page(rows),
                ..
            } => rows.iter().collect(),
            WorthFrame::Delta { changes, .. } => (changes.iter())
                .filter_map(|change| match change {
                    ProjectionValue::Enter { row, .. } | ProjectionValue::Update(row) => Some(row),
                    ProjectionValue::Params(_)
                    | ProjectionValue::Page(_)
                    | ProjectionValue::Leave(_) => None,
                })
                .collect(),
            WorthFrame::Reset { .. }
            | WorthFrame::Subscribe { .. }
            | WorthFrame::Unsubscribe
            | WorthFrame::Resume { .. }
            | WorthFrame::Action { .. }
            | WorthFrame::BlobChunk(_)
            | WorthFrame::UpToDate { .. }
            | WorthFrame::Revoked
            | WorthFrame::KeepAlive
            | WorthFrame::Answer(_)
            | WorthFrame::Credit { .. }
            | WorthFrame::Ack { .. }
            | WorthFrame::Withdraw
            | WorthFrame::PageTooLarge => Vec::new(),
        };
        let newest = (rows.into_iter())
            .filter_map(|row| {
                let (mut epoch, mut delta) = (None, None);
                for (index, value) in &row.fields {
                    match value {
                        Scalar::Int(n) if *index == 0 => epoch = Some(*n),
                        Scalar::Bytes(bytes) => delta = Some(bytes),
                        Scalar::Null
                        | Scalar::Bool(_)
                        | Scalar::Int(_)
                        | Scalar::UInt(_)
                        | Scalar::Text(_)
                        | Scalar::Entity(_)
                        | Scalar::Timestamp(_)
                        | Scalar::Decimal(_) => {}
                    }
                }
                Some((epoch?, delta?))
            })
            .max_by_key(|(epoch, _)| *epoch);
        match newest {
            Some((_, bytes)) => self.apply_page(&SignedRevocationDelta::from_bytes(bytes), now),
            None => Ok(None),
        }
    }
}
