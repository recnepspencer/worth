//! The Transaction Waterfall (WORTH's Network tab): filter bar + `⊘ Clear`,
//! full-width waterfall table when nothing is selected, or Chrome-Network-style
//! 56% / 44% horizontal split with the Request/Response Inspector Drawer.
mod contract;
mod drawer;

use spenstar_ui::egui::{Grid, RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{SchemaCatalog, TransactionEvent, TransactionOutcome};

use super::chips::chip_button;
use super::chrome::{ACCENT, GREEN, MUTED, RED};
use super::intent::Intent;
use super::layout::{scroll_body, split_panes};
use super::widgets::{badge, bar, clip, muted, notice};
use crate::capture::transactions::{kind_text, status_text, work_total};
use crate::capture::{TransactionFilter, Waterfall};
use crate::state::{Selection, WATERFALL_NOTICE};

pub(crate) fn draw(
    ui: &mut Ui,
    waterfall: &Waterfall,
    schema: &SchemaCatalog,
    selection: &Selection,
    intents: &mut Vec<Intent>,
) {
    if waterfall.is_withheld() {
        return notice(ui, "⊘ WITHHELD", Tone::Warning, WATERFALL_NOTICE);
    }
    filter_bar(ui, waterfall, selection.filter, intents);
    ui.add_space(4.);
    let events = waterfall.filtered(selection.filter);
    if events.is_empty() {
        return muted(ui, "No transactions match this filter yet.");
    }
    let selected = selection.transaction.and_then(|seq| waterfall.event(seq));
    match selected {
        Some(event) => split_panes(
            ui,
            "txn_split",
            0.56,
            intents,
            |ui, intents| rows(ui, &events, Some(event.seq), true, intents),
            |ui, intents| drawer::draw(ui, event, schema, intents),
        ),
        None => scroll_body(ui, "txn_full", |ui| {
            rows(ui, &events, None, false, intents);
        }),
    }
}

fn filter_bar(
    ui: &mut Ui,
    waterfall: &Waterfall,
    active: TransactionFilter,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        if chip_button(ui, "⊘ Clear", false) {
            intents.push(Intent::ClearWaterfall);
        }
        ui.separator();
        for filter in TransactionFilter::ALL {
            if chip_button(ui, filter.label(), active == filter) {
                intents.push(Intent::Filter(filter));
            }
        }
        if waterfall.dropped_total() > 0 {
            badge(ui, &format!("{} dropped by tap", waterfall.dropped_total()), Tone::Warning);
        }
    });
}

fn rows(
    ui: &mut Ui,
    events: &[&TransactionEvent],
    picked: Option<u64>,
    compact: bool,
    intents: &mut Vec<Intent>,
) {
    let peak = events.iter().map(|e| work_total(e)).max().unwrap_or(0).max(1);
    let bar_w = if compact { 58. } else { 110. };
    Grid::new(("waterfall", compact)).striped(true).spacing([10., 4.]).show(ui, |ui| {
        table_header(ui, compact);
        for event in events {
            let seq = RichText::new(format!("#{}", event.seq)).monospace().size(11.5).color(ACCENT);
            if ui.selectable_label(picked == Some(event.seq), seq).clicked() {
                let next = (picked != Some(event.seq)).then_some(event.seq);
                intents.push(Intent::Transaction(next));
            }
            cells(ui, event, compact);
            let total = work_total(event);
            ui.horizontal(|ui| {
                bar(ui, total as f32 / peak as f32, bar_w, ACCENT);
                ui.label(RichText::new(total.to_string()).size(11.).color(MUTED));
            });
            ui.end_row();
        }
    });
}

fn table_header(ui: &mut Ui, compact: bool) {
    let cols: &[&str] = match compact {
        true => &["#seq", "Kind", "Operation", "Branch", "Status", "Work"],
        false => &["#seq", "Kind", "Operation", "Branch", "Status", "Δ Records", "Effects", "Work"],
    };
    for title in cols {
        ui.label(RichText::new(*title).size(11.).strong().color(MUTED));
    }
    ui.end_row();
}

fn cells(ui: &mut Ui, event: &TransactionEvent, compact: bool) {
    let committed = matches!(event.outcome, TransactionOutcome::Committed { .. });
    ui.label(RichText::new(kind_text(event.kind)).size(11.5));
    ui.label(RichText::new(&event.operation_id).monospace().size(11.5));
    ui.label(RichText::new(&event.branch_name).monospace().size(11.).color(MUTED));
    let full_status = status_text(&event.outcome);
    let shown_status = if compact { clip(&full_status, 28) } else { full_status.clone() };
    let color = if committed { GREEN } else { RED };
    let label = ui.label(RichText::new(shown_status).monospace().size(11.).color(color));
    if compact && full_status.chars().count() > 28 {
        label.on_hover_text(full_status);
    }
    if !compact {
        ui.label(RichText::new(event.changed_record_count.to_string()).size(11.5));
        ui.label(RichText::new(event.emitted_effect_count.to_string()).size(11.5));
    }
}
