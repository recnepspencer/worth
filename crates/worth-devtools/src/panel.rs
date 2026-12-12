//! The tables every view is drawn from. A UI draws them as it likes (an
//! egui grid, a terminal); [`Panel::html`] writes the same ones as markup.

/// One titled table of plain, unescaped text.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Panel {
    pub title: String,
    /// Empty when the title says all there is.
    pub columns: Vec<&'static str>,
    pub rows: Vec<Vec<String>>,
}

impl Panel {
    pub(crate) fn new(
        title: impl Into<String>,
        columns: &[&'static str],
        rows: impl IntoIterator<Item = Vec<String>>,
    ) -> Self {
        Self {
            title: title.into(),
            columns: columns.to_vec(),
            rows: rows.into_iter().collect(),
        }
    }

    /// A line of text with no table under it.
    pub(crate) fn note(title: impl Into<String>) -> Self {
        Self::new(title, &[], [])
    }

    /// `panels` as one self-contained HTML fragment, every text escaped.
    pub fn html(panels: &[Self]) -> String {
        let mut out = String::from(
            "<section class=\"worth-devtools\"><style>\
             .worth-devtools{font:12px ui-monospace,monospace}\
             .worth-devtools table{border-collapse:collapse}\
             .worth-devtools td,.worth-devtools th\
             {border:1px solid #8884;padding:2px 6px;text-align:left}</style>",
        );
        for panel in panels {
            element(&mut out, "h3", &panel.title);
            if panel.columns.is_empty() {
                continue;
            }
            out.push_str("<table><tr>");
            for column in &panel.columns {
                element(&mut out, "th", column);
            }
            out.push_str("</tr>");
            for row in &panel.rows {
                out.push_str("<tr>");
                for cell in row {
                    element(&mut out, "td", cell);
                }
                out.push_str("</tr>");
            }
            out.push_str("</table>");
        }
        out.push_str("</section>");
        out
    }
}

fn element(out: &mut String, tag: &str, text: &str) {
    out.push('<');
    out.push_str(tag);
    out.push('>');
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
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
}
