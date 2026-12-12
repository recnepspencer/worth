//! How one disclosed field and one disclosed row render. A field is shown
//! exactly as the session disclosed it: a value, absent, withheld, or
//! `<redacted>` for every secret. Nothing here reads a row; the inspector
//! renders only what its session already disclosed, field by field from
//! the row's typed view.

use worth_query_host::{Disclosed, DisclosedField, EntityId, FieldType, Seal, Sealed, Value};

use crate::json::Json;

/// The text a secret field renders as, revealable or not.
pub const REDACTED: &str = "<redacted>";
/// The text a field withheld from the reader renders as.
pub const WITHHELD: &str = "<withheld>";
/// The text an absent optional field renders as.
pub const ABSENT: &str = "<absent>";

/// One field as its reader observes it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FieldCell {
    /// The disclosed value, rendered.
    Present(String),
    /// An optional field holding nothing.
    Absent,
    /// A field the reader may not observe; it carries nothing.
    Withheld,
    /// A secret: never rendered, even when the reader may reveal it.
    Redacted,
}

impl FieldCell {
    /// The cell of a field as a session disclosed it (`None`: absent).
    pub fn of(field: Option<&DisclosedField>) -> Self {
        match field {
            None => Self::Absent,
            Some(DisclosedField::Withheld) => Self::Withheld,
            Some(DisclosedField::Redacted(_) | DisclosedField::Revealable(_)) => Self::Redacted,
            Some(DisclosedField::Value(value)) => Self::value(value),
        }
    }

    /// The cell of a disclosed value: rendered, or redacted when sealed.
    fn value(value: &Value) -> Self {
        match render_value(value) {
            Some(text) => Self::Present(text),
            None => Self::Redacted,
        }
    }

    /// The cell of an open field of a row view: its value, or absent.
    pub fn open<T: FieldType + Clone>(value: &T) -> Self {
        match value.clone().write_slot() {
            Ok(None) => Self::Absent,
            Ok(Some(value)) => Self::value(&value),
            // A read projection that cannot be written back (a secret's
            // summary) never renders.
            Err(_) => Self::Redacted,
        }
    }

    /// The cell of a sensitive or capability-gated field of a row view.
    pub fn disclosed<T: FieldType + Clone>(field: &Disclosed<T>) -> Self {
        match field {
            Disclosed::Present(value) => Self::open(value),
            Disclosed::Absent => Self::Absent,
            Disclosed::Withheld => Self::Withheld,
        }
    }

    /// The cell of a secret field of a row view: never its contents.
    pub fn sealed<T>(field: &Sealed<T>) -> Self {
        match field.seal() {
            Seal::Absent => Self::Absent,
            Seal::Withheld => Self::Withheld,
            Seal::Revealable(_) | Seal::Redacted(_) => Self::Redacted,
        }
    }

    /// The cell of a commit's summary, which every reader of the commit
    /// observes: an empty one holds nothing.
    pub fn summary(summary: &str) -> Self {
        match summary.is_empty() {
            true => Self::Absent,
            false => Self::Present(summary.to_owned()),
        }
    }

    /// What a panel shows for the cell.
    pub fn display(&self) -> &str {
        match self {
            Self::Present(text) => text,
            Self::Absent => ABSENT,
            Self::Withheld => WITHHELD,
            Self::Redacted => REDACTED,
        }
    }

    pub(crate) fn json(&self) -> Json {
        match self {
            Self::Present(text) => Json::str(text.clone()),
            Self::Absent | Self::Withheld | Self::Redacted => Json::str(self.display()),
        }
    }
}

/// A value's text, or `None` for a sealed secret, which never renders.
fn render_value(value: &Value) -> Option<String> {
    Some(match value {
        Value::Secret(_) => return None,
        Value::Text(text) => text.to_string(),
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
        Value::UInt(value) => value.to_string(),
        Value::Entity(entity) => entity.to_string(),
        Value::Bytes(bytes) => format!("<{} bytes>", bytes.as_bytes().len()),
        Value::Float(_)
        | Value::Decimal(_)
        | Value::BigInt(_)
        | Value::Date(_)
        | Value::Timestamp(_)
        | Value::Name(_)
        | Value::Blob(_)
        | Value::Stamp(_) => format!("{value:?}"),
    })
}

/// One row as the inspecting session disclosed it, field by field.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RowView {
    row: String,
    entity: EntityId,
    fields: Vec<(String, FieldCell)>,
    stale: bool,
}

impl RowView {
    /// An empty view of `entity`, a row of the declared entity `row`.
    pub fn new(row: &str, entity: EntityId) -> Self {
        Self {
            row: row.to_owned(),
            entity,
            fields: Vec::new(),
            stale: false,
        }
    }

    /// Adds field `name` as the session disclosed it:
    /// `RowView::new(Task::ROW_NAME, id).field("title", FieldCell::open(&row.title))`.
    pub fn field(mut self, name: &str, cell: FieldCell) -> Self {
        self.fields.push((name.to_owned(), cell));
        self
    }

    pub fn row(&self) -> &str {
        &self.row
    }

    pub fn entity(&self) -> EntityId {
        self.entity
    }

    pub fn fields(&self) -> &[(String, FieldCell)] {
        &self.fields
    }

    /// The cell of field `name`, if the view holds it.
    pub fn cell(&self, name: &str) -> Option<&FieldCell> {
        (self.fields.iter()).find_map(|(field, cell)| (field == name).then_some(cell))
    }

    /// Whether a later commit changed the row since it was read. Its values
    /// are gone with it, since that commit may have moved the row out of
    /// the reader's reach field by field; the app reads it again.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub(crate) fn expire(&mut self) {
        self.stale = true;
        self.fields.clear();
    }

    pub(crate) fn json(&self) -> Json {
        Json::Obj(vec![
            ("row", Json::str(self.row.clone())),
            ("entity", Json::str(self.entity.to_string())),
            ("stale", Json::Bool(self.stale)),
            // `[name, cell]` pairs, in the order the app added them.
            (
                "fields",
                Json::arr(&self.fields, |(name, cell)| {
                    Json::Arr(vec![Json::str(name.clone()), cell.json()])
                }),
            ),
        ])
    }
}
