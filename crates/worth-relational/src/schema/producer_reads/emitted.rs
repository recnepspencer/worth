//! Canonical immutable output shared by the signal graph and settlement.
use super::{frozen::Frozen, EmittedEndpoint, Local, PlannedName};
use crate::rows::StoredCell;
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_value::{ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint};

pub(super) type Alternatives = (u32, (worth_id::EntityId, worth_id::EntityId));
pub(super) type Link = (u32, (EmittedEndpoint, EmittedEndpoint));
pub(crate) type Fields = Frozen<u32, StoredCell>;
pub(crate) type EmittedRows = Frozen<Local, Fields>;
pub(crate) type Children = Frozen<InlineBytes, InlineBytes>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Emissions {
    pub(crate) shared: Frozen<(worth_id::EntityId, InlineBytes), InlineBytes>,
    /// Dynamic keyed child nodes published by this node (`child_key -> payload`).
    pub(crate) children: Children,
    pub(crate) rows: EmittedRows,
    pub(crate) disputes: Option<Arc<BTreeSet<Alternatives>>>,
    pub(crate) links: Option<Arc<BTreeSet<Link>>>,
    pub(crate) names: Frozen<Local, PlannedName>,
    // The aspect id uses its canonical u32 width, as in Fields.
    pub(crate) bound: Frozen<(Local, u32), EmittedEndpoint>,
}

impl Emissions {
    /// Takes the rows `later` accepts and their names out of the set, which
    /// keeps its links. They bind only once the taken rows are back.
    pub(crate) fn split_off(&self, later: impl Fn(&Local) -> bool) -> (Self, Self) {
        let (early, late) = self.rows.partition(&later);
        let (names, late_names) = self.names.partition(&later);
        let ready = Self {
            rows: early,
            names,
            ..self.clone()
        };
        let taken = Self {
            rows: late,
            names: late_names,
            ..Self::default()
        };
        (ready, taken)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.shared.is_empty()
            && self.children.is_empty()
            && self.rows.is_empty()
            && self.links.is_none()
            && self.disputes.is_none()
            && self.names.is_empty()
            && self.bound.is_empty()
    }
}

impl Emissions {
    // The produced-value tag selects the extension. Ordinary writers keep
    // the same layout and journal bytes, including in signed archives.
    pub(crate) const BASE: TypeFingerprint = TypeFingerprint::__derived_new("worth.emissions", 7);

    pub(crate) fn write(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.children)?;
        out.write(&self.rows)?;
        out.write(self.links.as_deref().unwrap_or(&BTreeSet::new()))?;
        out.write(self.disputes.as_deref().unwrap_or(&BTreeSet::new()))?;
        out.write(&self.names)?;
        out.write(&self.bound)?;
        if !self.shared.is_empty() {
            out.write(&self.shared)?;
        }
        Ok(())
    }

    pub(crate) fn read(input: &mut ColumnReader<'_>, shared: bool) -> Result<Self, Error> {
        let rows = Self {
            children: input.read()?,
            rows: input.read()?,
            links: {
                let links: BTreeSet<Link> = input.read()?;
                (!links.is_empty()).then(|| Arc::new(links))
            },
            disputes: {
                let disputes: BTreeSet<Alternatives> = input.read()?;
                (!disputes.is_empty()).then(|| Arc::new(disputes))
            },
            names: input.read()?,
            bound: input.read()?,
            shared: if shared {
                input.read()?
            } else {
                Frozen::default()
            },
        };
        if rows.is_empty() || (shared && rows.shared.is_empty()) {
            return Err(Error::NonCanonical {
                reason: "empty emissions or shared answers must use the compact derived output tag",
            });
        }
        Ok(rows)
    }
}
