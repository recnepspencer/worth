//! The entity graph: each entity a node on an ellipse, each relation an
//! arrow from its source entity to its target. Clicking a node focuses it.
use std::collections::BTreeMap;
use std::f32::consts::TAU;

use spenstar_ui::egui::{Align2, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

use worth_query_host::facade::diagnostics::{RelationDescriptor, SchemaCatalog};

use super::super::chrome::{ACCENT, BORDER, MUTED, SURFACE, TEXT};
use super::super::intent::Intent;
use super::super::paint::arrow_between;

const HEIGHT: f32 = 152.;
const NODE: Vec2 = Vec2::new(132., 26.);

pub(super) fn draw(ui: &mut Ui, schema: &SchemaCatalog, focus: &str, intents: &mut Vec<Intent>) {
    let width = ui.available_width().max(320.);
    let (response, painter) = ui.allocate_painter(Vec2::new(width, HEIGHT), Sense::click());
    let nodes = layout(schema, response.rect);
    for relation in &schema.relations {
        let selected = relation.name == focus;
        edge(&painter, &nodes, relation, selected);
    }
    for (name, center) in &nodes {
        let rect = Rect::from_center_size(*center, NODE);
        let focused = *name == focus;
        painter.rect_filled(rect, 4., SURFACE);
        let stroke = Stroke::new(if focused { 2. } else { 1. }, if focused { ACCENT } else { BORDER });
        painter.rect_stroke(rect, 4., stroke, StrokeKind::Inside);
        let color = if focused { ACCENT } else { TEXT };
        painter.text(*center, Align2::CENTER_CENTER, *name, FontId::monospace(11.), color);
    }
    if let Some(at) = response.interact_pointer_pos().filter(|_| response.clicked()) {
        let hit = nodes.iter().find(|(_, c)| Rect::from_center_size(**c, NODE).contains(at));
        if let Some((name, _)) = hit {
            intents.push(Intent::SchemaFocus((*name).to_owned()));
        }
    }
}

/// Node centers on an ellipse inside `rect`, keyed by entity name.
fn layout(schema: &SchemaCatalog, rect: Rect) -> BTreeMap<&str, Pos2> {
    let count = schema.entities.len().max(1) as f32;
    let radius = Vec2::new(
        (rect.width() / 2. - NODE.x * 0.56).max(40.),
        (rect.height() / 2. - NODE.y * 0.9).max(30.),
    );
    schema
        .entities
        .iter()
        .enumerate()
        .map(|(i, entity)| {
            let angle = TAU * i as f32 / count - TAU / 4.;
            let offset = Vec2::new(angle.cos() * radius.x, angle.sin() * radius.y);
            (entity.name.as_str(), rect.center() + offset)
        })
        .collect()
}

fn edge(
    painter: &spenstar_ui::egui::Painter,
    nodes: &BTreeMap<&str, Pos2>,
    relation: &RelationDescriptor,
    selected: bool,
) {
    let (Some(from), Some(to)) = (
        nodes.get(relation.from_entity.as_str()),
        nodes.get(relation.to_entity.as_str()),
    ) else {
        return;
    };
    let stroke = Stroke::new(if selected { 2. } else { 1.2 }, if selected { ACCENT } else { MUTED });
    let label_at = if from == to {
        let loop_center = *from + Vec2::new(0., -NODE.y * 0.85);
        painter.circle_stroke(loop_center, 11., stroke);
        loop_center + Vec2::new(0., -15.)
    } else {
        arrow_between(painter, *from, *to, NODE / 2., stroke)
    };
    let font = FontId::proportional(10.);
    painter.text(label_at, Align2::CENTER_BOTTOM, &relation.name, font, stroke.color);
}
