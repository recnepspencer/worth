//! The Indexes & Signal tab: Managed Indexes table at the top, then each
//! reachability closure's size, ceiling and readers, followed by structured
//! dark metric cards for Signal Graph, Reactivity Metrics, and
//! Bridge Last Explanations.
mod signal_cards;

use spenstar_ui::egui::Ui;
use spenstar_ui::feedback::Tone;

use super::layout::scroll_body;
use super::widgets::{card, muted, notice, section, table, yes};
use crate::capture::IndexesView;
use crate::state::WATERFALL_NOTICE;

pub(crate) fn draw(ui: &mut Ui, view: &IndexesView) {
    scroll_body(ui, "indexes_body", |ui| {
        indexes_table(ui, view);
        if view.withheld {
            return notice(ui, "⊘ WITHHELD", Tone::Warning, WATERFALL_NOTICE);
        }
        ui.add_space(6.);
        closures_table(ui, view);
        ui.add_space(6.);
        signal_cards::draw(ui, view);
    });
}

fn indexes_table(ui: &mut Ui, view: &IndexesView) {
    section(ui, "Managed Indexes");
    let rows: Vec<Vec<String>> = view
        .rows
        .iter()
        .map(|row| {
            let index = &row.index;
            vec![
                index.name.clone(),
                index.entity.clone(),
                format!("{} v{}", index.provider, index.provider_version),
                index.structure.clone(),
                format!("{} ({})", index.probe_type, index.probe_scalar_family),
                index.maintenance.clone(),
                yes(index.has_refinement),
                row.updates.map_or_else(|| "⊘".into(), |n| n.to_string()),
            ]
        })
        .collect();
    card(ui, false, |ui| {
        let header = ["index", "entity", "provider", "structure", "probe", "maintenance", "refined", "updates"];
        table(ui, "indexes", &header, &rows);
    });
}

fn closures_table(ui: &mut Ui, view: &IndexesView) {
    section(ui, "Reachability Closures");
    let closures = match &view.closures {
        Some(Ok(closures)) if !closures.is_empty() => closures,
        Some(Err(denial)) => return notice(ui, "CLOSURES REFUSED", Tone::Danger, denial),
        _ => return muted(ui, "The program declares no reachability closure."),
    };
    let ceiling = |value: Option<String>| value.unwrap_or_else(|| "—".into());
    let rows: Vec<Vec<String>> = closures
        .iter()
        .map(|closure| {
            vec![
                closure.relation.clone(),
                closure.index.clone(),
                closure.pairs.to_string(),
                ceiling(closure.max_depth.map(|depth| depth.to_string())),
                ceiling(closure.max_pairs.map(|pairs| pairs.to_string())),
                closure.budget_text(),
                ceiling((!closure.abilities.is_empty()).then(|| closure.abilities.join(", "))),
            ]
        })
        .collect();
    card(ui, closures.iter().any(|closure| closure.over_budget.is_some()), |ui| {
        let header = ["relation", "index", "entries", "max depth", "max pairs", "budget", "read by"];
        table(ui, "closures", &header, &rows);
    });
}
