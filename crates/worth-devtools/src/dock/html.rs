//! A self-contained HTML rendering of the dock model, for a web view or a
//! saved snapshot. Every text it shows is escaped.

use worth_query_ops::{DerivedCauseTree, ImpactReport, LiveId, QueryPlan};

use super::model::{change_kind, outcome_text, DockModel};
use super::DevToolsDock;
use crate::{LiveFrame, LiveReport};

fn live_measures(report: &LiveReport) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut record = |name: &str, value: String| rows.push(vec![name.to_owned(), value]);
    record("wakes delivered", report.wakes_delivered.to_string());
    record("evaluations", report.evaluations.to_string());
    match report.frame {
        LiveFrame::PageReset { rows, plan } => {
            record("frame", "Reset".into());
            record("reset rows", rows.to_string());
            let path = match plan {
                QueryPlan::Scan => "Scan".into(),
                QueryPlan::Ordered { index } => format!("Ordered: {index}"),
                QueryPlan::Spatial { index } => format!("Spatial: {index}"),
            };
            record("page plan at reset", path);
        }
        LiveFrame::PageDelta {
            enters,
            updates,
            leaves,
            patched_fields,
        } => {
            record("frame", "Delta".into());
            record("enters", enters.to_string());
            record("updates", updates.to_string());
            record("leaves", leaves.to_string());
            record("patched fields", patched_fields.to_string());
        }
        LiveFrame::GroupReset { buckets } => {
            record("frame", "Reset".into());
            record("reset buckets", buckets.to_string());
        }
        LiveFrame::GroupDelta { upserts, removes } => {
            record("frame", "Delta".into());
            record("bucket upserts", upserts.to_string());
            record("bucket removes", removes.to_string());
        }
        LiveFrame::Pending => record("frame", "Pending".into()),
        LiveFrame::Quiet => record("frame", "Quiet".into()),
    }
    if let Some(work) = report.work {
        record("last rows touched", work.last_rows_touched.to_string());
        record(
            "last buckets touched",
            work.last_buckets_touched.to_string(),
        );
        record("fold work", work.fold_work.to_string());
        record("used bulk rebuild", work.used_bulk_rebuild.to_string());
    }
    rows
}

impl<P: worth_query_decl::lowering::ProgramScope> DevToolsDock<P> {
    /// An independent fragment for a poll the application already performed.
    pub fn render_live(report: &LiveReport) -> String {
        let mut out = String::from("<section class=\"worth-devtools\">");
        table(
            &mut out,
            "Live poll",
            &["measure", "value"],
            live_measures(report),
        );
        out.push_str("</section>");
        out
    }

    /// Render the pin's disclosed results and the same session's current
    /// readers. Discard the fragment on a viewer change or a refused read.
    #[cfg_attr(doc, doc = include_str!("../../tests/suite/causal_inspection_requires_the_subject_field.md"))]
    pub fn render_causes<F: Copy>(
        forward: &ImpactReport<F>,
        backward: Option<&DerivedCauseTree<F>>,
        readers: &[LiveId],
        label: impl Fn(F) -> String,
    ) -> String {
        let mut out = String::from("<section class=\"worth-devtools\">");
        forward_impact(&mut out, forward, &label);
        if let Some(tree) = backward {
            backward_causes(&mut out, tree, &label);
        } else {
            out.push_str("<p>Backward causes: no explanation available</p>");
        }
        table(
            &mut out,
            "Session readers",
            &["live handle"],
            readers.iter().map(|id| vec![format!("{id:?}")]),
        );
        out.push_str("</section>");
        out
    }
}

fn forward_impact<F: Copy>(
    out: &mut String,
    forward: &ImpactReport<F>,
    label: &dyn Fn(F) -> String,
) {
    table(
        out,
        &format!("Forward impact (truncated: {})", forward.truncated),
        &["entity", "derived field"],
        forward
            .derived
            .iter()
            .map(|(entity, field)| vec![entity.diagnostic(), label(*field)]),
    );
    table(
        out,
        "Declared invariants",
        &["name"],
        forward
            .invariants
            .iter()
            .map(|name| vec![(*name).to_owned()]),
    );
}

fn backward_causes<F: Copy>(
    out: &mut String,
    tree: &DerivedCauseTree<F>,
    label: &dyn Fn(F) -> String,
) {
    table(
        out,
        &format!("Backward causes (truncated: {})", tree.truncated),
        &[
            "output entity",
            "output field",
            "input entity",
            "input field",
        ],
        tree.edges
            .iter()
            .map(|((output, field), (input, dependency))| {
                vec![
                    output.diagnostic(),
                    label(*field),
                    input.diagnostic(),
                    label(*dependency),
                ]
            }),
    );
}

/// The model as one HTML panel.
pub(super) fn render(model: &DockModel) -> String {
    let mut out = String::from(
        "<section class=\"worth-devtools\"><style>.worth-devtools{font:12px ui-monospace,monospace}\
         .worth-devtools table{border-collapse:collapse}.worth-devtools td,.worth-devtools th\
         {border:1px solid #8884;padding:2px 6px;text-align:left}</style>",
    );
    let Some(view) = &model.view else {
        out.push_str("<p>Not refreshed yet.</p></section>");
        return out;
    };
    let head = format!(
        "principal {} on branch {}",
        view.principal.diagnostic(),
        view.branch.get()
    );
    heading(&mut out, &head);
    table(
        &mut out,
        "History",
        &["commit", "kind", "summary", "actor"],
        view.history.iter().map(|c| {
            vec![
                c.commit.to_string(),
                format!("{:?}", c.kind),
                c.summary.display().to_owned(),
                c.actor.display().to_owned(),
            ]
        }),
    );
    table(
        &mut out,
        "Transactions",
        &["outcome", "summary", "actor", "elapsed µs"],
        view.transactions.iter().map(|t| {
            let elapsed = t
                .work
                .map_or_else(String::new, |work| work.elapsed_micros.to_string());
            vec![
                outcome_text(&t.outcome),
                t.summary.display().to_owned(),
                t.actor.display().to_owned(),
                elapsed,
            ]
        }),
    );
    table(
        &mut out,
        "Row changes",
        &["entity", "row", "change"],
        view.changes.iter().map(|c| {
            vec![
                c.entity.diagnostic(),
                c.row.to_owned(),
                change_kind(&c.kind),
            ]
        }),
    );
    for row in &view.rows {
        let title = format!(
            "{} {}{}",
            row.row(),
            row.entity().diagnostic(),
            if row.is_stale() { " (stale)" } else { "" }
        );
        table(
            &mut out,
            &title,
            &["field", "value"],
            row.fields()
                .iter()
                .map(|(name, cell)| vec![name.clone(), cell.display().to_owned()]),
        );
    }
    table(
        &mut out,
        "Branches",
        &["name", "id", "current"],
        view.branches.iter().map(|b| {
            vec![
                b.name.clone(),
                b.branch.get().to_string(),
                b.current.to_string(),
            ]
        }),
    );
    table(
        &mut out,
        "Bookmarks",
        &["name", "commit"],
        view.bookmarks
            .iter()
            .map(|b| vec![b.name.clone().unwrap_or_default(), b.commit.to_string()]),
    );
    if let Some(health) = &model.health {
        let census = &health.census;
        table(
            &mut out,
            "Holders",
            &[
                "sessions",
                "snapshots",
                "gestures",
                "subscriptions",
                "uploads",
            ],
            [vec![
                census.sessions.to_string(),
                census.pinned_snapshots.to_string(),
                census.workspace_gestures.to_string(),
                census.live_subscriptions.to_string(),
                census.blob_staging_leases.to_string(),
            ]],
        );
    }
    out.push_str("</section>");
    out
}

fn heading(out: &mut String, text: &str) {
    out.push_str("<h3>");
    escape(out, text);
    out.push_str("</h3>");
}

fn table(
    out: &mut String,
    title: &str,
    columns: &[&str],
    rows: impl IntoIterator<Item = Vec<String>>,
) {
    heading(out, title);
    out.push_str("<table><tr>");
    for column in columns {
        out.push_str("<th>");
        escape(out, column);
        out.push_str("</th>");
    }
    out.push_str("</tr>");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str("<td>");
            escape(out, &cell);
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
}

fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}
