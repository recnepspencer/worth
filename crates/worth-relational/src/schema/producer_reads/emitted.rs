//! Canonical immutable output shared by the signal graph and settlement.
use super::{frozen::Frozen, EmittedEndpoint, Local, PlannedName};
use crate::rows::StoredCell;
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_value::{
    ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint, WorthBinaryValue,
};

pub(super) type Link = (u32, (EmittedEndpoint, EmittedEndpoint));
pub(crate) type Fields = Frozen<u32, StoredCell>;
pub(crate) type EmittedRows = Frozen<Local, Fields>;
pub(crate) type Children = Frozen<InlineBytes, InlineBytes>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Emissions {
    /// Dynamic keyed child nodes published by this node (`child_key -> payload`).
    pub(crate) children: Children,
    pub(crate) rows: EmittedRows,
    pub(crate) links: Option<Arc<BTreeSet<Link>>>,
    pub(crate) names: Frozen<Local, PlannedName>,
}

impl Emissions {
    pub(crate) fn is_empty(&self) -> bool {
        self.children.is_empty()
            && self.rows.is_empty()
            && self.links.is_none()
            && self.names.is_empty()
    }
}

impl WorthBinaryValue for Emissions {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.emissions", 5);
    const MIN_WIRE_BYTES: usize = 16;
    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.children)?;
        out.write(&self.rows)?;
        out.write(self.links.as_deref().unwrap_or(&BTreeSet::new()))?;
        out.write(&self.names)
    }
    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
            children: input.read()?,
            rows: input.read()?,
            links: {
                let links: BTreeSet<Link> = input.read()?;
                (!links.is_empty()).then(|| Arc::new(links))
            },
            names: input.read()?,
        })
    }
}
