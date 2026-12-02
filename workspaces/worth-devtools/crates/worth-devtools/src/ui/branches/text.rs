//! Calm typography for the Branches tab: colored and muted inline text in
//! place of status pills, so only controls, graph tips and a conflict box.
use spenstar_ui::egui::{Color32, Direction, RichText, Ui};

use super::super::chrome::{GREEN, MUTED, RED};
use crate::capture::branches::EntityHunk;

/// One run of colored text.
pub(super) type Part = (String, Color32);

/// `2 auto-merged · 1 conflict`: parts joined by muted middle dots, reading
/// left to right even inside a right-to-left row.
pub(super) fn tally(ui: &mut Ui, parts: &[Part]) {
    let reversed = ui.layout().main_dir() == Direction::RightToLeft;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let ordered: Vec<&Part> = if reversed { parts.iter().rev().collect() } else { parts.iter().collect() };
        for (index, (text, color)) in ordered.into_iter().enumerate() {
            if index > 0 {
                ui.label(RichText::new("·").size(11.).color(MUTED));
            }
            ui.label(RichText::new(text).size(11.).color(*color));
        }
    });
}

/// A record's changes in words: auto-merged and conflicts, else `+a -r`.
pub(super) fn hunk_parts(hunk: &EntityHunk) -> Vec<Part> {
    let (conflicts, auto) = (hunk.conflicts(), hunk.auto_merged());
    let mut parts = Vec::new();
    if auto > 0 {
        parts.push((format!("{auto} auto-merged"), GREEN));
    }
    if conflicts > 0 {
        parts.push((plural(conflicts, "conflict"), RED));
    }
    if parts.is_empty() {
        let (added, removed) = hunk.signs();
        parts.push((format!("+{added}"), GREEN));
        parts.push((format!("-{removed}"), RED));
    }
    parts
}

pub(super) fn plural(n: usize, noun: &str) -> String {
    if n == 1 { format!("1 {noun}") } else { format!("{n} {noun}s") }
}
