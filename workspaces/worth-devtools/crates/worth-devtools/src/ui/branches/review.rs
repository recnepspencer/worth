//! The followed durable merge review as one line of text, `Review #3 · Open`,
//! with its full phase, next conflict and sealed packet on hover.
use spenstar_ui::egui::{RichText, Ui};

use super::super::chrome::{ACCENT, AMBER, GREEN, MUTED, RED};
use super::super::format::short_prefix;
use crate::capture::branches::{ReviewStatus, ReviewView};

/// `Review #3 · Open` in its phase's color, with the rest on hover.
pub(super) fn status(ui: &mut Ui, review: &Result<ReviewView, String>) {
    let review = match review {
        Ok(review) => review,
        Err(denial) => {
            ui.label(RichText::new("Review refused").size(11.).color(RED)).on_hover_text(denial);
            return;
        }
    };
    let color = match review.status {
        ReviewStatus::Open { .. } => AMBER,
        ReviewStatus::Settled { .. } => GREEN,
        ReviewStatus::Cancelled => MUTED,
        _ => ACCENT,
    };
    let label = RichText::new(review.pill_label()).size(11.).strong().color(color);
    ui.label(label).on_hover_text(hover(review));
}

fn hover(review: &ReviewView) -> String {
    let mut lines = vec![review.status.label()];
    match &review.next_conflict {
        Some(c) => lines.push(format!("Next conflict #{} · {} ({})", c.index, c.subject, c.kind)),
        None => lines.push("No unresolved conflicts".to_owned()),
    }
    match &review.packet {
        Some(Ok(packet)) => {
            lines.push(format!("SHA-256 {}", short_prefix(&packet.digest_hex, 16)));
            lines.push(format!(
                "{} base(s) · {} change(s) · {} resolved",
                packet.merge_bases, packet.changes, packet.resolved_conflicts
            ));
        }
        Some(Err(denial)) => lines.push(format!("Packet: {denial}")),
        None => {}
    }
    lines.join("\n")
}
