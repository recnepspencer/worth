//! A record's hunk lines as diff rows: field edits `-`/`+`, set changes,
//! MonotonicCounter sums under their base, and inline 3-way conflicts. Every
//! changed row names the branch that made the change in its lane color,
//! and its merge rule in quiet muted text.
use spenstar_ui::egui::{Color32, Label, RichText, Ui};

use super::super::chrome::{GREEN, MUTED, TEXT};
use super::hunks::{row, Mark, Tint};
use crate::capture::branches::{
    ChangeOrigin, ConflictCard, CounterSumView, EntityHunk, HunkLine, LineSign, PolicyBadge,
};

/// The compared pair as the rows name and color it.
pub(super) struct Sides<'a> {
    pub target: &'a str,
    pub source: &'a str,
    pub target_color: Color32,
    pub source_color: Color32,
    /// A raw diff says `only on`; a merge preview names the branch alone.
    pub raw: bool,
}

impl Sides<'_> {
    /// `● primary` in its lane color, `● only on primary` in a raw diff.
    fn origin(&self, origin: ChangeOrigin) -> Mark {
        let says = if self.raw { "only on " } else { "" };
        match origin {
            ChangeOrigin::Target => Mark::Text(format!("● {says}{}", self.target), self.target_color),
            ChangeOrigin::Source => Mark::Text(format!("● {says}{}", self.source), self.source_color),
            ChangeOrigin::Both => Mark::Text("● both branches".to_owned(), GREEN),
        }
    }

    /// The branch rightmost, then the merge rule, if it merged on its own.
    fn marks(&self, origin: ChangeOrigin, policy: Option<PolicyBadge>) -> Vec<Mark> {
        let rule = policy.and_then(rule_text).map(|text| Mark::Text(text.to_owned(), MUTED));
        std::iter::once(self.origin(origin)).chain(rule).collect()
    }
}

/// A merge rule in words: `combined`, `auto-merged · counter`.
const fn rule_text(policy: PolicyBadge) -> Option<&'static str> {
    match policy {
        PolicyBadge::MonotonicCounter => Some("auto-merged · counter"),
        PolicyBadge::AdditiveSet => Some("combined"),
        PolicyBadge::Custom => Some("custom rule"),
        PolicyBadge::FailOnConflict => None,
    }
}

pub(super) fn lines(ui: &mut Ui, hunk: &EntityHunk, sides: &Sides<'_>) {
    for line in &hunk.lines {
        match line {
            HunkLine::Field { sign, field, value, policy, origin } => {
                let marks = sides.marks(*origin, *policy);
                row(ui, tint(*sign), field, &marks, |ui| text(ui, value, TEXT));
            }
            HunkLine::Edge { sign, relation, to, policy, origin } => {
                let mark = if *sign == LineSign::Removed { "-" } else { "+" };
                let marks = sides.marks(*origin, *policy);
                row(ui, tint(*sign), relation, &marks, |ui| text(ui, &format!("{mark} {to}"), TEXT));
            }
            HunkLine::Counter { field, sum } => counter(ui, field, sum, sides),
            HunkLine::Conflict(card) => conflict(ui, card, sides),
        }
    }
}

const fn tint(sign: LineSign) -> Tint {
    match sign {
        LineSign::Context => Tint::Context,
        LineSign::Removed => Tint::Removed,
        LineSign::Added => Tint::Added,
    }
}

fn text(ui: &mut Ui, value: &str, color: Color32) {
    let label = Label::new(RichText::new(value).monospace().size(11.5).color(color)).truncate();
    ui.add(label).on_hover_text(value);
}

fn base(ui: &mut Ui, field: &str, value: &str) {
    row(ui, Tint::Context, field, &[], |ui| {
        text(ui, value, MUTED);
        ui.label(RichText::new("(base)").size(10.5).color(MUTED));
    });
}

/// `  EffortMins  30  (base)` over `+ EffortMins  30  +15 (primary)  +25 (side)  →  70`;
/// a branch that left the counter alone adds no `+0` term.
fn counter(ui: &mut Ui, field: &str, sum: &CounterSumView, sides: &Sides<'_>) {
    base(ui, field, &sum.base.to_string());
    let rule = rule_text(PolicyBadge::MonotonicCounter).unwrap_or_default();
    let marks = [sides.origin(sum.origin()), Mark::Text(rule.to_owned(), MUTED)];
    row(ui, Tint::Added, field, &marks, |ui| {
        ui.spacing_mut().item_spacing.x = 10.;
        text(ui, &sum.base.to_string(), TEXT);
        let terms = [(sum.ours, sides.target, sides.target_color), (sum.theirs, sides.source, sides.source_color)];
        for (delta, branch, color) in terms.into_iter().filter(|(delta, ..)| *delta != 0) {
            text(ui, &format!("{delta:+} ({branch})"), color);
        }
        let merged = RichText::new(format!("→  {}", sum.merged)).monospace().size(11.5).strong();
        ui.label(merged.color(GREEN));
    });
}

/// Base as context, `<` the target's value, `>` the source's, each naming its
/// branch; the `>` row carries the one boxed `Conflict` alert.
fn conflict(ui: &mut Ui, card: &ConflictCard, sides: &Sides<'_>) {
    let alert = Mark::Alert("Conflict".to_owned(), sides.source_color);
    let kind = if card.is_field_resolvable { "field-resolvable" } else { card.kind.as_str() };
    let kind = Mark::Text(kind.to_owned(), MUTED);
    let theirs_tint = Tint::Theirs(sides.source_color);
    let (Some(ours), Some(theirs)) = (&card.ours, &card.theirs) else {
        row(ui, theirs_tint, &card.kind, &[alert, kind], |ui| text(ui, &card.subject, TEXT));
        return;
    };
    let field = card.field.as_deref().unwrap_or(&card.subject);
    if let Some(value) = &card.base {
        base(ui, field, value);
    }
    let from_target = sides.origin(ChangeOrigin::Target);
    row(ui, Tint::Ours(sides.target_color), sides.target, &[from_target], |ui| text(ui, ours, TEXT));
    let from_source = sides.origin(ChangeOrigin::Source);
    row(ui, theirs_tint, sides.source, &[alert, from_source, kind], |ui| text(ui, theirs, TEXT));
}
