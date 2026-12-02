//! The Storage & WAL Health tab: 2-column split with Store Media + Retained
//! Storage on the left (~52%) and the Performed Publication Journal on the
//! right (~48%) so all metrics and the journal sit cleanly above the fold.
use spenstar_ui::egui::{RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::HomeStorageHealth;

use super::chips::{chip, chip_button};
use super::chrome::{ACCENT, GREEN, MUTED, RED, TEXT};
use super::format::format_bytes;
use super::intent::Intent;
use super::layout::split_panes;
use super::widgets::{card, kv, kv_hover, muted, notice, solid, table};
use crate::capture::{JournalView, StorageView};
use crate::state::WATERFALL_NOTICE;

pub(crate) fn draw(ui: &mut Ui, view: &StorageView, intents: &mut Vec<Intent>) {
    home_header(ui, view);
    ui.add_space(4.);
    split_panes(
        ui,
        "storage_split",
        0.52,
        intents,
        |ui, _| health_pane(ui, view),
        |ui, intents| journal_pane(ui, view, intents),
    );
}

fn home_header(ui: &mut Ui, view: &StorageView) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Home Storage").size(12.).strong().color(TEXT));
        match &view.location {
            Some(path) => {
                ui.label(RichText::new(path.display().to_string()).monospace().size(11.).color(MUTED));
            }
            None => solid(ui, "Memory Home", Tone::Neutral),
        }
    });
}

fn health_pane(ui: &mut Ui, view: &StorageView) {
    match &view.health {
        Ok(health) => {
            media_card(ui, health);
            retained_card(ui, health);
        }
        Err(denial) => notice(ui, "HEALTH REFUSED", Tone::Danger, denial),
    }
}

fn media_card(ui: &mut Ui, health: &HomeStorageHealth) {
    let Some(media) = &health.media else {
        return card(ui, false, |ui| {
            ui.label(RichText::new("Store Media").size(11.5).strong().color(ACCENT));
            muted(ui, "A Memory Home has no store media.");
        });
    };
    let danger = !media.is_conserved() || media.saturated();
    card(ui, danger, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Store Media").size(11.5).strong().color(ACCENT));
            let (lbl, color) = if danger { ("ATTENTION", RED) } else { ("✓ CONSERVED", GREEN) };
            chip(ui, lbl, color.gamma_multiply(0.16), color.gamma_multiply(0.6), color);
        });
        let ops = format!("{} attempted / {} completed", media.attempted_operations(), media.completed_operations());
        kv(ui, "Operations", &ops);
        kv(ui, "Denied before effect", &media.denied_before_effect().to_string());
        let faults = format!("{} / {}", media.partial_effects(), media.indeterminate_effects());
        kv(ui, "Partial / indeterminate", &faults);
        let written = media.completed_bytes();
        kv_hover(ui, "Bytes written", &format_bytes(written), &format!("{written} bytes"));
        kv(ui, "Syncs (file / full)", &format!("{} / {}", media.file_syncs(), media.full_syncs()));
        kv(ui, "Conserved / saturated", &format!("{} / {}", media.is_conserved(), media.saturated()));
    });
}

fn retained_card(ui: &mut Ui, health: &HomeStorageHealth) {
    let r = &health.retained;
    card(ui, false, |ui| {
        ui.label(RichText::new("Retained Storage").size(11.5).strong().color(ACCENT));
        let roots = format!("{} current / {} held / {} reclaimable", r.current_roots, r.held_roots, r.reclaimable_roots);
        kv(ui, "Roots", &roots);
        kv(ui, "Catalog artifacts", &r.catalog_artifacts.to_string());
        kv_bytes(ui, "Current-root bytes", r.current_root_authoritative_bytes);
        kv_bytes(ui, "History-only bytes", r.held_history_only_authoritative_bytes);
        kv_bytes(ui, "Reclaimable bytes", r.reclaimable_only_authoritative_bytes);
        kv_bytes(ui, "Owner footprint", r.authoritative_owner_footprint_bytes);
        kv(ui, "Active frontier pins", &health.active_frontier_pins.to_string());
    });
}

fn kv_bytes(ui: &mut Ui, key: &str, bytes: u64) {
    kv_hover(ui, key, &format_bytes(bytes), &format!("{bytes} bytes"));
}

fn journal_pane(ui: &mut Ui, view: &StorageView, intents: &mut Vec<Intent>) {
    match &view.journal {
        None => notice(ui, "⊘ WITHHELD", Tone::Warning, WATERFALL_NOTICE),
        Some(Err(denial)) => notice(ui, "JOURNAL REFUSED", Tone::Danger, denial),
        Some(Ok(journal)) => journal_card(ui, journal, intents),
    }
}

fn journal_card(ui: &mut Ui, journal: &JournalView, intents: &mut Vec<Intent>) {
    card(ui, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Performed Publication Journal").size(11.5).strong().color(ACCENT));
            muted(ui, format!("page {} · examined {}", journal.page_number, journal.examined));
            if journal.pending {
                solid(ui, "PENDING", Tone::Warning);
            }
        });
        ui.add_space(4.);
        let rows: Vec<Vec<String>> = journal
            .rows
            .iter()
            .map(|row| {
                vec![
                    format!("#{}", row.commit.ordinal()),
                    row.generation.to_string(),
                    row.branch.clone(),
                    row.incarnation.to_string(),
                ]
            })
            .collect();
        table(ui, "storage_journal", &["commit", "generation", "branch", "incarnation"], &rows);
        ui.add_space(6.);
        ui.horizontal(|ui| {
            if journal.page_number > 1 && chip_button(ui, "◀ Prev", false) {
                intents.push(Intent::JournalPrevious);
            }
            if let Some(next) = &journal.next
                && chip_button(ui, "Next ▶", false)
            {
                intents.push(Intent::JournalNext(next.clone()));
            }
        });
    });
}
