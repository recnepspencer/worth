//! Chrome-Network-style Request/Response Inspector Drawer for one transaction:
//! outcome & metadata card, declared operation contract, and work ledger table.
use std::collections::BTreeMap;

use spenstar_ui::egui::{Align, Layout, RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{SchemaCatalog, TransactionEvent, TransactionOutcome};

use super::contract;
use super::super::chips::chip_button;
use super::super::chrome::{ACCENT, MUTED, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{card, kv, muted, solid, table};
use crate::capture::transactions::{kind_text, status_text};

pub(super) fn draw(
    ui: &mut Ui,
    event: &TransactionEvent,
    schema: &SchemaCatalog,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("#{} · {}", event.seq, event.operation_id))
                .size(12.5)
                .strong()
                .color(TEXT),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if chip_button(ui, "×", false) {
                intents.push(Intent::Transaction(None));
            }
        });
    });
    ui.add_space(4.);
    outcome_card(ui, event);
    contract::draw(ui, schema, &event.operation_id);
    ledger_card(ui, event);
}

fn outcome_card(ui: &mut Ui, event: &TransactionEvent) {
    let refused = matches!(event.outcome, TransactionOutcome::Refused { .. });
    card(ui, refused, |ui| {
        ui.horizontal_wrapped(|ui| {
            let tone = if refused { Tone::Danger } else { Tone::Success };
            solid(ui, &status_text(&event.outcome), tone);
            if let TransactionOutcome::Refused { category: Some(category), .. } = &event.outcome {
                kv(ui, "Category", &format!("{category:?}"));
            }
        });
        ui.horizontal_wrapped(|ui| {
            kv(ui, "Kind", kind_text(event.kind));
            kv(ui, "Branch", &event.branch_name);
            kv(ui, "Δ Records", &event.changed_record_count.to_string());
            kv(ui, "Effects", &event.emitted_effect_count.to_string());
            let family = event.aftermath_correlation_family.as_deref().unwrap_or("—");
            kv(ui, "Aftermath", family);
        });
    });
}

fn ledger_card(ui: &mut Ui, event: &TransactionEvent) {
    card(ui, false, |ui| {
        ui.label(RichText::new("Work Ledger").size(11.5).strong().color(ACCENT));
        ui.add_space(2.);
        let rows = ledger_rows(event);
        if rows.is_empty() {
            muted(ui, "The ledger counted no declared work.");
        } else {
            table(ui, "waterfall_ledger", &["work", "declaration", "count"], &rows);
        }
        let summary = format!(
            "inv {} · idx {} · prod {} (cut {}) · read {} (hit {}) · sig {}",
            event.work_ledger.invariant_evals_total(),
            event.work_ledger.managed_index_updates_total(),
            event.work_ledger.producer_evals_total(),
            event.work_ledger.producer_early_cutoffs.values().sum::<u64>(),
            event.work_ledger.reading_computes_total(),
            event.work_ledger.reading_cache_hits.values().sum::<u64>(),
            event.work_ledger.signal_node_evals_total(),
        );
        ui.add_space(3.);
        ui.label(RichText::new(summary).monospace().size(10.5).color(MUTED));
    });
}

fn ledger_rows(event: &TransactionEvent) -> Vec<Vec<String>> {
    let ledger = &event.work_ledger;
    let mut rows = Vec::new();
    for (work, counts) in [
        ("invariant eval", &ledger.invariant_evals),
        ("index update", &ledger.managed_index_updates),
        ("producer eval", &ledger.producer_evals),
        ("producer cut-off", &ledger.producer_early_cutoffs),
        ("reading compute", &ledger.reading_computes),
        ("reading cache hit", &ledger.reading_cache_hits),
    ] {
        push(&mut rows, work, counts);
    }
    for ((stage, node), count) in &ledger.signal_node_evals {
        let name = stage.as_ref().map_or_else(|| node.clone(), |stage| format!("{stage}/{node}"));
        rows.push(vec!["signal node eval".into(), name, count.to_string()]);
    }
    rows
}

fn push(rows: &mut Vec<Vec<String>>, work: &str, counts: &BTreeMap<String, u64>) {
    for (name, count) in counts {
        rows.push(vec![work.to_owned(), name.clone(), count.to_string()]);
    }
}
