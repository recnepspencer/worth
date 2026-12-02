//! Records of one pinned commit as a principal's disclosure shows them, for a
//! schema-driven inspector.
//!
//! The same disclosure that governs a diff governs an inspection: a principal
//! that reads the whole product is shown every application record, and one
//! that does not is shown, of a kind its scopes disclose and a reach covers,
//! only the disclosed columns of each record, and never an emergency-elevation
//! record. Which records it reaches is the host's question to ask: each record
//! carries the keys it is reached by. No record identity leaves this module;
//! a reference names its target by key, or by an opaque coordinate the host
//! seals, and only where the target itself would be shown.
use std::collections::{BTreeMap, BTreeSet};

use worth_foundational::facade::AspectValue;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::identity::{EntityId, KindId};

use super::disclosure::{Projection, WorthQueryDisclosureGrant};
use super::policies::FieldRef;
use super::subject_reach::{reach_column, WorthQueryReachKey};
use super::WorthQueryBranchMergeDenial as Denial;
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_query::facade::ports::ApplicationRuntimeCoreInternalPort as _;

mod reader;

pub use reader::{inspect_edges, inspect_records};

/// What one principal may be shown of any commit, admitted before anything is
/// read: its disclosure, and the column each kind is keyed and reached by.
pub struct WorthQueryInspection {
    shown: Projection,
    /// Each covered kind's reaches, in declaration order, by position.
    reaches: BTreeMap<KindId, Vec<(usize, FieldRef)>>,
}

/// How a shown record is named: by its canonical unique key, or, where its kind
/// has none and the whole product is shown, by a coordinate only the host may
/// seal into an opaque handle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryInspectedKey {
    Unique(AspectValue),
    Keyless([u8; 24]),
}

/// A record as it may be named to a principal: its kind, its key and every key
/// a reach asks about it by. Where a reach covers its kind, it is shown only if
/// the principal reaches it under each of them.
#[derive(Clone, Debug)]
pub struct WorthQueryInspectedTarget {
    entity: String,
    key: WorthQueryInspectedKey,
    reaches: Vec<(usize, AspectValue)>,
}

impl WorthQueryInspectedTarget {
    pub fn entity(&self) -> &str {
        &self.entity
    }

    pub const fn key(&self) -> &WorthQueryInspectedKey {
        &self.key
    }

    /// Each reach asked about the record, by position, with the key it asks by.
    pub fn reaches(&self) -> &[(usize, AspectValue)] {
        &self.reaches
    }
}

/// A shown field: a scalar, or a reference that names its target only where
/// the target would itself be shown.
#[derive(Clone, Debug)]
pub enum WorthQueryInspectedValue {
    Scalar(AspectValue),
    Reference(Option<WorthQueryInspectedTarget>),
}

/// One `(aspect, field)` and its value.
pub type WorthQueryInspectedField = (String, String, WorthQueryInspectedValue);

/// One live record of the inspected kind and its disclosed fields.
#[derive(Clone, Debug)]
pub struct WorthQueryInspectedRecord {
    id: EntityId,
    kind: KindId,
    target: WorthQueryInspectedTarget,
    fields: Vec<WorthQueryInspectedField>,
}

impl WorthQueryInspectedRecord {
    pub const fn target(&self) -> &WorthQueryInspectedTarget {
        &self.target
    }

    pub fn fields(&self) -> &[WorthQueryInspectedField] {
        &self.fields
    }
}

/// One live relation joining an inspected record to a shown one.
#[derive(Clone, Debug)]
pub struct WorthQueryInspectedEdge {
    pub relation: String,
    /// Whether the inspected record is its source.
    pub outgoing: bool,
    pub other: WorthQueryInspectedTarget,
    /// Its payload, read only where the whole product is shown.
    pub payload: Vec<WorthQueryInspectedField>,
}

/// What an inspection of one kind finds.
#[derive(Debug)]
pub enum WorthQueryInspectedKind {
    /// No application entity has that name.
    Unknown,
    /// The principal is shown no record of it.
    Withheld,
    /// Every live record of it the disclosure shows, in no promised order.
    Records(Vec<WorthQueryInspectedRecord>),
}

impl WorthQueryInspection {
    /// Whether the whole product is shown, so no reach is asked.
    pub const fn is_whole(&self) -> bool {
        self.shown.is_whole()
    }

    /// Whether records of `kind` may be shown at all: the whole product shows
    /// every one; otherwise a scope must disclose the kind and a reach cover it.
    fn inspects(&self, kind: KindId) -> bool {
        self.shown.shows_entity(kind) && (self.is_whole() || self.reaches.contains_key(&kind))
    }
}

/// Admit what `grant` shows of any commit, keyed by `reaches`. Nothing is read.
pub fn admit_inspection<Schema: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<Schema>,
    grant: &WorthQueryDisclosureGrant<'_, Schema>,
    reaches: &[WorthQueryReachKey],
) -> Result<WorthQueryInspection, Denial> {
    let provider = application.inner.runtime.primary_provider_ref();
    let layout = provider.graph_ref().layout_ref();
    let shown = match grant.whole {
        true => Projection::Whole,
        false => {
            let mut declared = BTreeSet::new();
            for scope in &grant.scopes {
                declared.extend(scope.subjects(&layout, false)?);
            }
            Projection::Within {
                declared,
                reach: None,
            }
        }
    };
    let mut keyed = BTreeMap::<KindId, Vec<(usize, FieldRef)>>::new();
    for (at, reach) in reaches.iter().enumerate() {
        let (kind, column) = reach_column(&layout, reach.column())?;
        keyed.entry(kind).or_default().push((at, column));
    }
    Ok(WorthQueryInspection {
        shown,
        reaches: keyed,
    })
}
