//! A followed durable merge review, read from the Home's review custody:
//! its phase, the next conflict of an open session and the sealed packet.
use worth_query_host::facade::branches::{MergeReviewId, ResumedReview, ReviewPacket};
use worth_query_host::{InstallableProgram, Session};

use super::dto::{PacketView, ReviewStatus, ReviewView};
use super::values::{conflict_card, format_denial, hex_digest};

pub fn review<P: InstallableProgram>(
    session: &Session<'_, P>,
    id: MergeReviewId,
) -> Result<ReviewView, String> {
    let catalog = session.branches();
    let resumed = catalog.resume_review(id).map_err(format_denial)?;
    let mut next_conflict = None;
    let status = match resumed {
        ResumedReview::Open(mut open) => {
            let session_revision = open.session_revision();
            next_conflict = open
                .next_unresolved(session)
                .map_err(format_denial)?
                .map(|unresolved| conflict_card(unresolved.index() as usize, unresolved.conflict()));
            ReviewStatus::Open { session_revision }
        }
        ResumedReview::Resolved(sealed) => ReviewStatus::Sealed {
            session_revision: sealed.session_revision(),
        },
        ResumedReview::Proposed(_) => ReviewStatus::Proposed,
        ResumedReview::Settled { revision } => ReviewStatus::Settled { revision: revision.get() },
        ResumedReview::Cancelled => ReviewStatus::Cancelled,
    };
    let packet = matches!(status, ReviewStatus::Sealed { .. } | ReviewStatus::Proposed)
        .then(|| catalog.review_packet(id).map(|p| packet(&p)).map_err(format_denial));
    Ok(ReviewView { review: id, status, next_conflict, packet })
}

fn packet(packet: &ReviewPacket) -> PacketView {
    PacketView {
        digest_hex: hex_digest(&packet.digest().bytes()),
        merge_bases: packet.merge_bases().len(),
        changes: packet.changes().len(),
        resolved_conflicts: packet.resolved_conflicts().len(),
    }
}
