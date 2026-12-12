//! The drill-down on one field, from a pin's own answers.

use worth_query_host::{DerivedCauseTree, ImpactReport, LiveId};

use crate::panel::Panel;

/// What a pin answered about one field, as tables: `forward` from
/// `PinnedSnapshot::impact`, `backward` from `why_derived` on the same pin
/// (`None` reads "no explanation available"), and `readers` from
/// `Session::live_impact` in the session that pinned it. `label` names a
/// field from the application's declarations. Each direction says whether
/// its own answer was truncated. Drop the tables with the view they were
/// asked from: when `DockModel::generation` moves.
#[cfg_attr(doc, doc = include_str!("../tests/suite/causal_inspection_requires_the_subject_field.md"))]
pub fn cause_panels<F: Copy>(
    forward: &ImpactReport<F>,
    backward: Option<&DerivedCauseTree<F>>,
    readers: &[LiveId],
    label: impl Fn(F) -> String,
) -> Vec<Panel> {
    let derived = (forward.derived.iter()).map(|(row, field)| vec![row.to_string(), label(*field)]);
    let invariants = (forward.invariants.iter()).map(|name| vec![(*name).to_owned()]);
    vec![
        Panel::new(
            format!("Forward impact (truncated: {})", forward.truncated),
            &["entity", "derived field"],
            derived,
        ),
        Panel::new("Declared invariants", &["name"], invariants),
        backward.map_or_else(
            || Panel::note("Backward causes: no explanation available"),
            |tree| backward_panel(tree, &label),
        ),
        Panel::new(
            "Session readers",
            &["live handle"],
            readers.iter().map(|id| vec![format!("{id:?}")]),
        ),
    ]
}

fn backward_panel<F: Copy>(tree: &DerivedCauseTree<F>, label: &dyn Fn(F) -> String) -> Panel {
    Panel::new(
        format!("Backward causes (truncated: {})", tree.truncated),
        &[
            "output entity",
            "output field",
            "input entity",
            "input field",
        ],
        (tree.edges.iter()).map(|((output, field), (input, dependency))| {
            vec![
                output.to_string(),
                label(*field),
                input.to_string(),
                label(*dependency),
            ]
        }),
    )
}
