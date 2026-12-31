//! Canonical immutable output shared by the signal graph and settlement.
use super::{frozen::Frozen, EmittedEndpoint, Local, PlannedName};
use crate::rows::StoredCell;
use std::collections::BTreeSet;
use std::sync::Arc;
use worth_value::{
    ColumnReader, ColumnWriter, Error, InlineBytes, TypeFingerprint, WorthBinaryValue,
};

pub(super) type Alternatives = (u32, (worth_id::EntityId, worth_id::EntityId));
pub(super) type Link = (u32, (EmittedEndpoint, EmittedEndpoint));
pub(crate) type Fields = Frozen<u32, StoredCell>;
pub(crate) type EmittedRows = Frozen<Local, Fields>;
pub(crate) type Children = Frozen<InlineBytes, InlineBytes>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Emissions {
    pub(crate) shared: Frozen<super::shared::Key, super::shared::Answer>,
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
    // Settlements without emissions retain their signed wire identity.
    // The produced-value tag and the frame's own fingerprint identify
    // the layout of a nonempty set, including shared answers.
    pub(crate) const BASE: TypeFingerprint = TypeFingerprint::__derived_new("worth.emissions", 7);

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

impl WorthBinaryValue for Emissions {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::__derived_new("worth.emissions", 8);
    const MIN_WIRE_BYTES: usize = 28;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        out.write(&self.children)?;
        out.write(&self.rows)?;
        out.write(self.links.as_deref().unwrap_or(&BTreeSet::new()))?;
        out.write(self.disputes.as_deref().unwrap_or(&BTreeSet::new()))?;
        out.write(&self.names)?;
        out.write(&self.bound)?;
        out.write(&self.shared)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        Ok(Self {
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
            shared: input.read()?,
        })
    }
}
