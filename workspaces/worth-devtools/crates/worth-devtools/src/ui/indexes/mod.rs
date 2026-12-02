//! The Indexes & Signal tab: Managed Indexes table at the top, followed by
//! structured dark metric cards for Signal Graph, Reactivity Metrics, and
//! Bridge Last Explanations.
mod signal_cards;

use spenstar_ui::egui::Ui;
use spenstar_ui::feedback::Tone;

use super::layout::scroll_body;
use super::widgets::{card, notice, section, table, yes};
use crate::capture::IndexesView;
use crate::state::WATERFALL_NOTICE;

pub(crate) fn draw(ui: &mut Ui, view: &IndexesView) {
    scroll_body(ui, "indexes_body", |ui| {
        indexes_table(ui, view);
        if view.withheld {
            return notice(ui, "⊘ WITHHELD", Tone::Warning, WATERFALL_NOTICE);
        }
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
