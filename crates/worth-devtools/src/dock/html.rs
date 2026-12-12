//! A self-contained HTML rendering of the dock model, for a web view or a
//! saved snapshot. Every text it shows is escaped.

use super::model::{change_kind, outcome_text, DockModel};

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
        view.principal,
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
        view.changes
            .iter()
            .map(|c| vec![c.entity.to_string(), c.row.to_owned(), change_kind(&c.kind)]),
    );
    for row in &view.rows {
        let title = format!(
            "{} {}{}",
            row.row(),
            row.entity(),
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
