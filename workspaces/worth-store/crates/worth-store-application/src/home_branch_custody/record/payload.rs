//! Record envelope and operation payload encoding.
use super::*;

pub(super) fn emit(
    home: HomeIdentity,
    position: u64,
    audit_count: u64,
    record: &CustodyRecord,
    out: &mut Frame<'_>,
) {
    out.bytes(MAGIC);
    out.bytes(&VERSION.to_le_bytes());
    out.bytes(&home.bytes());
    out.u64(position);
    out.u64(audit_count);
    match record {
        CustodyRecord::ReviewOpened {
            opening,
            frontier_pin,
        } => {
            out.tag(0);
            out.u64(frontier_pin.ordinal());
            encode_opening(opening, out);
        }
        CustodyRecord::ReviewImported {
            opening,
            frontier_pin,
            import,
            audit,
        } => {
            out.tag(17);
            out.u64(frontier_pin.ordinal());
            encode_opening(opening, out);
            encode_import(import, out);
            encode_audit(audit, out);
        }
        CustodyRecord::ReviewResolved {
            review,
            revision,
            conflict,
            choice,
            author,
        } => {
            out.review(1, *review, *revision);
            out.bytes(&conflict.to_le_bytes());
            out.choice(choice);
            out.principal(author);
        }
        CustodyRecord::ReviewSealed {
            review,
            revision,
            digest,
            author,
        } => {
            out.review(2, *review, *revision);
            out.bytes(digest);
            out.principal(author);
        }
        CustodyRecord::ReviewSubmitted {
            review,
            revision,
            author,
        } => {
            out.review(3, *review, *revision);
            out.principal(author);
        }
        CustodyRecord::ReviewMaterialized {
            review,
            revision,
            candidate,
            digest,
        } => {
            out.review(22, *review, *revision);
            candidate.emit(out);
            out.bytes(digest);
        }
        CustodyRecord::ReviewCancelled { review, revision } => out.review(4, *review, *revision),
        CustodyRecord::SettlementBegun {
            review,
            revision,
            key,
            expected_revision,
            approver,
        } => {
            out.review(5, *review, *revision);
            out.bytes(key);
            out.u64(*expected_revision);
            out.principal(approver);
        }
        CustodyRecord::SettlementLanded {
            review,
            revision,
            commit,
            audit,
        } => {
            out.review(16, *review, *revision);
            out.u64(*commit);
            encode_audit(audit, out);
        }
        CustodyRecord::SettlementVoided { review } => out.review(7, *review, 0),
        CustodyRecord::PromotionAllocated(intent) => {
            out.tag(8);
            encode_intent(intent, out);
        }
        CustodyRecord::PromotionBegun {
            promotion,
            promoter,
        } => {
            out.promotion(9, *promotion);
            out.principal(promoter);
        }
        CustodyRecord::PromotionLanded {
            promotion,
            revision,
            commit,
        } => {
            out.promotion(10, *promotion);
            out.u64(*revision);
            out.u64(*commit);
        }
        CustodyRecord::PromotionVoided { promotion } => out.promotion(11, *promotion),
        CustodyRecord::PromotionReleased { promotion } => out.promotion(14, *promotion),
        CustodyRecord::ProvenanceReconciled { branch, revision } => {
            out.tag(15);
            out.u64(*branch);
            out.u64(*revision);
        }
        CustodyRecord::Provenance(provenance) => {
            out.tag(12);
            for value in [
                provenance.branch,
                provenance.revision,
                provenance.commit,
                provenance.origin,
            ] {
                out.u64(value);
            }
            out.tag(kind_tag(provenance.kind));
        }
        CustodyRecord::Audit(audit) => {
            out.tag(13);
            encode_audit(audit, out);
        }
        CustodyRecord::NavigationAudit {
            incarnation,
            revision,
            audit,
        } => {
            out.tag(21);
            out.u64(*incarnation);
            out.u64(*revision);
            encode_audit(audit, out);
        }
        CustodyRecord::UndoStepRecorded(step) => {
            out.tag(18);
            [step.branch, step.commit, step.base].map(|value| out.u64(value));
            out.tag(u8::from(step.label.is_some()));
            out.text(step.label.as_ref().map_or("", |label| label.as_str()));
        }
        CustodyRecord::RedoTipPinned { branch, tip } => {
            out.tag(19);
            [*branch, tip.tip_commit, tip.frontier_pin.ordinal()].map(|value| out.u64(value));
        }
        CustodyRecord::RedoTipReleased { branch } => {
            out.tag(20);
            out.u64(*branch);
        }
    }
}
