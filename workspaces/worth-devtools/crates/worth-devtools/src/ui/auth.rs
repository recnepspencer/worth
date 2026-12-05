//! The Auth & ReBAC tab: compact Principal + 6-chip Branch capabilities bar at
//! the top, followed by a 2-column split (Authorization Catalog 62% | Live
//! Entity Disclosure Probes 38%) so everything sits cleanly above the fold.
use std::time::SystemTime;

use spenstar_ui::egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use spenstar_ui::feedback::Tone;

use super::chips::{chip, danger_chip};
use super::chrome::{ACCENT, AMBER, BORDER, GREEN, MUTED, SURFACE, TEXT};
use super::format::format_duration;
use super::layout::split_panes;
use super::widgets::{card, kv, muted, notice, outline, solid, table};
use crate::capture::{AuthView, EntityProbe};

pub(crate) fn draw(ui: &mut Ui, auth: &AuthView, probes: &[EntityProbe]) {
    principal_bar(ui, auth);
    ui.add_space(4.);
    split_panes(
        ui,
        "auth_split",
        0.62,
        &mut (),
        |ui, _| {
            catalog_pane(ui, auth);
            observed_pane(ui, auth);
        },
        |ui, _| probes_pane(ui, probes),
    );
}

fn principal_bar(ui: &mut Ui, auth: &AuthView) {
    card(ui, auth.expired, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            ui.label(RichText::new("Principal").size(11.5).strong().color(ACCENT));
            kv(ui, "Subject", &auth.subject);
            kv(ui, "Issuer", &auth.issuer);
            kv(ui, "Audience", &auth.audience);
            kv(ui, "Method", &auth.method);
            kv(ui, "Expires", &expiry(auth.expires_at));
            if auth.expired {
                danger_chip(ui, "EXPIRED");
            }
        });
        ui.add_space(4.);
        if let Err(denial) = &auth.capabilities {
            notice(ui, "CAPABILITIES REFUSED", Tone::Danger, denial);
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            ui.label(RichText::new("Branch capabilities:").size(11.).color(MUTED));
            for (ability, held) in auth.ability_chips() {
                match held {
                    true => chip(
                        ui,
                        &format!("✓ {ability}"),
                        GREEN.gamma_multiply(0.18),
                        GREEN.gamma_multiply(0.65),
                        GREEN,
                    ),
                    false => chip(ui, &format!("× {ability}"), SURFACE, BORDER, MUTED),
                };
            }
        });
    });
}

fn catalog_pane(ui: &mut Ui, auth: &AuthView) {
    let catalog = &auth.catalog;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Authorization Catalog").size(12.).strong().color(TEXT));
        for policy in &catalog.policies {
            outline(ui, policy, Tone::Accent);
        }
    });
    ui.add_space(4.);
    if catalog.policies.is_empty() && catalog.abilities.is_empty() {
        return muted(ui, "The program declares no authorization.");
    }
    let rows: Vec<Vec<String>> = catalog
        .ability_policies
        .iter()
        .map(|p| {
            // Each path's compiled plan: one entry per step, paths separated.
            let plan = p.step_plans.iter().map(|steps| steps.join(" → ")).collect::<Vec<_>>().join(" | ");
            vec![p.ability.clone(), p.scope_entity.clone(), p.policy.clone(), p.path_count.to_string(), plan]
        })
        .collect();
    card(ui, false, |ui| {
        table(ui, "auth_abilities", &["ability", "scope", "policy", "paths", "plan"], &rows);
    });
    if !catalog.principal_bindings.is_empty() {
        let bindings: Vec<Vec<String>> = catalog
            .principal_bindings
            .iter()
            .map(|b| {
                let path = format!("{} → {} via {}", b.mapping_entity, b.principal_entity, b.target_relation);
                vec![b.binding.clone(), path]
            })
            .collect();
        card(ui, false, |ui| {
            table(ui, "auth_bindings", &["principal binding", "path"], &bindings);
        });
    }
}

/// Authorization work the kept transactions did, by evaluating owner.
fn observed_pane(ui: &mut Ui, auth: &AuthView) {
    let Some(observed) = &auth.observed else { return };
    ui.add_space(4.);
    ui.label(RichText::new("Observed Authorization Work").size(12.).strong().color(TEXT));
    if observed.is_empty() {
        return muted(ui, "No kept transaction evaluated an authorization path.");
    }
    let rows: Vec<Vec<String>> = observed
        .iter()
        .map(|work| {
            let counts = [
                work.paths_evaluated,
                work.edges_inspected,
                work.index_entries_read,
                work.index_fallbacks,
                work.verdicts_reused,
            ];
            std::iter::once(work.owner.clone()).chain(counts.map(|n| n.to_string())).collect()
        })
        .collect();
    card(ui, observed.iter().any(|work| work.index_fallbacks > 0), |ui| {
        let header = ["owner", "paths", "edges", "closure entries", "live fallbacks", "reused"];
        table(ui, "auth_observed", &header, &rows);
    });
}

fn probes_pane(ui: &mut Ui, probes: &[EntityProbe]) {
    let disclosed = probes.iter().filter(|p| p.disclosed()).count();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Live Entity Disclosure Probes").size(12.).strong().color(TEXT));
        chip(
            ui,
            &format!("{disclosed} / {} visible", probes.len()),
            ACCENT.gamma_multiply(0.16),
            ACCENT.gamma_multiply(0.6),
            ACCENT,
        );
    });
    ui.add_space(4.);
    for probe in probes {
        probe_row(ui, probe);
    }
}

fn probe_row(ui: &mut Ui, probe: &EntityProbe) {
    let (ok, color, mark, status) = match &probe.outcome {
        Ok(()) => (true, GREEN, "✓", "disclosed".to_owned()),
        Err(denial) => (false, AMBER, "⊘", format!("{denial:?}")),
    };
    Frame::new()
        .fill(SURFACE)
        .stroke(Stroke::new(1., if ok { BORDER } else { AMBER.gamma_multiply(0.45) }))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(format!("{mark} {}", probe.entity)).monospace().size(11.5).strong().color(color));
                if ok {
                    solid(ui, "DISCLOSED", Tone::Success);
                } else {
                    chip(ui, &status, AMBER.gamma_multiply(0.14), AMBER.gamma_multiply(0.55), AMBER);
                }
            });
        });
    ui.add_space(4.);
}

/// Human-readable remaining duration until `at`, or how long ago it passed.
fn expiry(at: SystemTime) -> String {
    match at.duration_since(SystemTime::now()) {
        Ok(left) => format!("in {}", format_duration(left.as_secs())),
        Err(passed) => format!("{} ago", format_duration(passed.duration().as_secs())),
    }
}
