//! Chrome-Network-style Request/Response Inspector Drawer for one transaction:
//! outcome & metadata card, declared operation contract, and work ledger table.
//! A refused write shows its codes, the rule that refused and the head it
//! left unchanged.
use spenstar_ui::egui::{Align, Layout, RichText, Ui};
use spenstar_ui::feedback::Tone;

use worth_query_host::facade::diagnostics::{
    RefusedTransaction, SchemaCatalog, TransactionEvent, WorkLedgerSummary,
};
use worth_query_host::facade::undo::UndoHeadToken;

use super::contract;
use super::super::chips::chip_button;
use super::super::chrome::{ACCENT, MUTED, TEXT};
use super::super::intent::Intent;
use super::super::widgets::{card, kv, muted, solid, table};
use crate::capture::ledger::ledger_rows;
use crate::capture::transactions::{duration_text, kind_text, refusal_text, status_text};
use crate::capture::WaterfallEntry;

pub(super) fn draw(
    ui: &mut Ui,
    entry: WaterfallEntry<'_>,
    schema: &SchemaCatalog,
    intents: &mut Vec<Intent>,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{} · {}", entry.label(), entry.operation_id()))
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
    match entry {
        WaterfallEntry::Committed(event) => outcome_card(ui, event),
        WaterfallEntry::Refused(refused) => refusal_card(ui, refused),
    }
    contract::draw(ui, schema, entry.operation_id());
    ledger_card(ui, entry.work_ledger());
}

fn refusal_card(ui: &mut Ui, refused: &RefusedTransaction) {
    card(ui, true, |ui| {
        ui.horizontal_wrapped(|ui| {
            solid(ui, &refusal_text(refused), Tone::Danger);
            let category = refused.category.map_or_else(|| "—".into(), |c| format!("{c:?}"));
            kv(ui, "Category", &category);
            kv(ui, "Domain code", refused.domain_refusal_code.as_deref().unwrap_or("—"));
            kv(ui, "Rule", refused.rule.as_deref().unwrap_or("—"));
            kv(ui, "Report", &refused.report_code);
        });
        ui.horizontal_wrapped(|ui| {
            kv(ui, "Kind", kind_text(refused.kind));
            kv(ui, "Branch", &refused.branch_name);
            kv(ui, "After", &format!("#{}", refused.after_seq));
            kv(ui, "Time", &duration_text(Some(refused.duration)));
        });
        ui.horizontal_wrapped(|ui| {
            let (tone, verdict) = match refused.head_unchanged() {
                true => (Tone::Success, "Nothing committed"),
                false => (Tone::Warning, "Head moved while it ran"),
            };
            solid(ui, verdict, tone);
            kv(ui, "Head before", &head_text(refused.head_before.as_ref()));
            kv(ui, "Head after", &head_text(refused.head_after.as_ref()));
        });
    });
}

/// A head as its reference generation; every commit advances it.
pub(crate) fn head_text(head: Option<&UndoHeadToken>) -> String {
    head.map_or_else(|| "unobserved".into(), |head| format!("g{}", head.generation()))
}

fn outcome_card(ui: &mut Ui, event: &TransactionEvent) {
    card(ui, false, |ui| {
        ui.horizontal_wrapped(|ui| {
            solid(ui, &status_text(&event.outcome), Tone::Success);
        });
        ui.horizontal_wrapped(|ui| {
            kv(ui, "Kind", kind_text(event.kind));
            kv(ui, "Branch", &event.branch_name);
            kv(ui, "Δ Records", &event.changed_record_count.to_string());
            kv(ui, "Effects", &event.emitted_effect_count.to_string());
            let family = event.aftermath_correlation_family.as_deref().unwrap_or("—");
            kv(ui, "Aftermath", family);
            kv(ui, "Time", &duration_text(event.duration));
        });
    });
}

fn ledger_card(ui: &mut Ui, ledger: &WorkLedgerSummary) {
    card(ui, false, |ui| {
        ui.label(RichText::new("Work Ledger").size(11.5).strong().color(ACCENT));
        ui.add_space(2.);
        let rows: Vec<Vec<String>> = ledger_rows(ledger)
            .into_iter()
            .map(|row| vec![row.work.to_owned(), row.declaration, row.count.to_string()])
            .collect();
        if rows.is_empty() {
            muted(ui, "The ledger counted no declared work.");
        } else {
            table(ui, "waterfall_ledger", &["work", "declaration", "count"], &rows);
        }
        let summary = format!(
            "inv {} · idx {} · prod {} (cut {}) · read {} (hit {}) · sig {} · auth {}",
            ledger.invariant_evals_total(),
            ledger.managed_index_updates_total(),
            ledger.producer_evals_total(),
            ledger.producer_early_cutoffs.values().sum::<u64>(),
            ledger.reading_computes_total(),
            ledger.reading_cache_hits.values().sum::<u64>(),
            ledger.signal_node_evals_total(),
            ledger.authorization_paths_evaluated.values().sum::<u64>(),
        );
        ui.add_space(3.);
        ui.label(RichText::new(summary).monospace().size(10.5).color(MUTED));
    });
}
