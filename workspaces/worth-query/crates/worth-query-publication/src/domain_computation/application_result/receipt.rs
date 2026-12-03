use std::sync::{Arc, OnceLock};
use worth_foundational::facade::CanonicalDigestId;
use worth_query_execution::facade::{
    causal_inspection::WorthQueryApplicationQueryObservation,
    primary_graph::{
        DeferredStandingObservation, StandingPointReadReceiptSummary,
        WorthQueryApplicationQueryAccessReceipt,
    },
};
use worth_query_installation::facade::WorthQueryInstalledApplicationQueryIdentity;

use super::WorthQueryApplicationQueryPublicationInspection;
use super::WorthQueryPublishedApplicationBasis;
use super::WorthQueryPublishedApplicationDisclosure;
use super::WorthQueryPublishedApplicationQueryTerminalRelease;
use super::WorthQueryPublishedApplicationReadWork;
use crate::application_aftermath::WorthQueryPublishedCanonicalWork;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryPublishedApplicationQueryOmissionPosture {
    NoOmission,
    GovernedOmission,
}

enum PublicationObservation {
    Eager(Option<WorthQueryApplicationQueryObservation>),
    Deferred {
        source: Arc<dyn DeferredStandingObservation>,
        cache: OnceLock<Option<WorthQueryApplicationQueryObservation>>,
    },
}

impl PublicationObservation {
    fn get(&self) -> Option<&WorthQueryApplicationQueryObservation> {
        match self {
            Self::Eager(obs) => obs.as_ref(),
            Self::Deferred { source, cache } => cache.get_or_init(|| source.observation()).as_ref(),
        }
    }
}

impl Clone for PublicationObservation {
    fn clone(&self) -> Self {
        match self {
            Self::Eager(obs) => Self::Eager(obs.clone()),
            Self::Deferred { source, cache } => match cache.get() {
                Some(obs) => Self::Eager(obs.clone()),
                None => Self::Deferred {
                    source: Arc::clone(source),
                    cache: OnceLock::new(),
                },
            },
        }
    }
}

impl PartialEq for PublicationObservation {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

impl Eq for PublicationObservation {}

impl std::fmt::Debug for PublicationObservation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PublicationObservation")
            .finish_non_exhaustive()
    }
}

enum ReceiptIdentityText {
    Eager(Arc<str>),
    Query {
        identity: WorthQueryInstalledApplicationQueryIdentity,
        rendered: OnceLock<String>,
    },
    Parameter {
        identity: CanonicalDigestId,
        rendered: OnceLock<String>,
    },
}

impl ReceiptIdentityText {
    fn as_str(&self) -> &str {
        match self {
            Self::Eager(text) => text,
            Self::Query { identity, rendered } => {
                rendered.get_or_init(|| identity.render_support_hex())
            }
            Self::Parameter { identity, rendered } => rendered.get_or_init(|| identity.render_hex()),
        }
    }
}

impl Clone for ReceiptIdentityText {
    fn clone(&self) -> Self {
        match self {
            Self::Eager(text) => Self::Eager(Arc::clone(text)),
            Self::Query { identity, rendered } => Self::Query {
                identity: identity.clone(),
                rendered: rendered
                    .get()
                    .map(|text| {
                        let cell = OnceLock::new();
                        let _ = cell.set(text.clone());
                        cell
                    })
                    .unwrap_or_default(),
            },
            Self::Parameter { identity, rendered } => Self::Parameter {
                identity: *identity,
                rendered: rendered
                    .get()
                    .map(|text| {
                        let cell = OnceLock::new();
                        let _ = cell.set(text.clone());
                        cell
                    })
                    .unwrap_or_default(),
            },
        }
    }
}

impl PartialEq for ReceiptIdentityText {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for ReceiptIdentityText {}

impl std::fmt::Debug for ReceiptIdentityText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Publication-owned evidence derived from one completed application query.
///
/// The display projection accompanies its original sealed query observation,
/// when the completed lane retained one. The observation carries no current
/// permission. Consumers cannot construct this receipt; inspection must freshly
/// admit its real source through the installed binding.
///
/// ```compile_fail
/// use worth_query_execution::facade::primary_graph::WorthQueryApplicationQueryAccessReceipt;
/// use worth_query_publication::facade::domain_computation::WorthQueryApplicationQueryPublicationReceipt;
///
/// fn counterfeit(
///     terminal: WorthQueryApplicationQueryAccessReceipt,
/// ) -> WorthQueryApplicationQueryPublicationReceipt {
///     let _ = terminal;
///     WorthQueryApplicationQueryPublicationReceipt {
///         result_count: todo!(),
///         ordinary_work_units: todo!(),
///         disclosure: todo!(),
///         publication_work: todo!(),
///         terminal_release: todo!(),
///     }
/// }
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationQueryPublicationReceipt {
    observation: PublicationObservation,
    query_identity: ReceiptIdentityText,
    parameter_binding_identity: ReceiptIdentityText,
    basis: WorthQueryPublishedApplicationBasis,
    result_count: usize,
    ordinary_work_units: usize,
    read_work: WorthQueryPublishedApplicationReadWork,
    authorization_work_units: usize,
    disclosure: WorthQueryPublishedApplicationDisclosure,
    publication_work: WorthQueryPublishedCanonicalWork,
    terminal_release: WorthQueryPublishedApplicationQueryTerminalRelease,
}

impl WorthQueryApplicationQueryPublicationReceipt {
    pub(super) fn from_terminal(
        terminal: &WorthQueryApplicationQueryAccessReceipt,
        observation: Option<WorthQueryApplicationQueryObservation>,
    ) -> Self {
        let disclosure = WorthQueryPublishedApplicationDisclosure::capture(terminal.disclosure());
        Self {
            observation: PublicationObservation::Eager(observation),
            query_identity: ReceiptIdentityText::Eager(Arc::from(
                terminal.query_identity().render_support_hex(),
            )),
            parameter_binding_identity: ReceiptIdentityText::Eager(Arc::from(
                terminal.parameter_binding_identity().render_hex(),
            )),
            basis: WorthQueryPublishedApplicationBasis::capture(terminal),
            result_count: terminal.result_count(),
            ordinary_work_units: terminal.total_work_units(),
            read_work: WorthQueryPublishedApplicationReadWork::capture(terminal),
            authorization_work_units: terminal.authorization_work().observation_work_units(),
            disclosure,
            publication_work: WorthQueryPublishedCanonicalWork::from_owner(
                terminal.canonical_work().publication(),
            ),
            terminal_release: WorthQueryPublishedApplicationQueryTerminalRelease::capture(terminal),
        }
    }

    pub(super) fn from_standing_point_read(
        summary: StandingPointReadReceiptSummary,
        deferred_observation: Arc<dyn DeferredStandingObservation>,
    ) -> Self {
        Self {
            observation: PublicationObservation::Deferred {
                source: deferred_observation,
                cache: OnceLock::new(),
            },
            query_identity: ReceiptIdentityText::Query {
                identity: summary.query_identity,
                rendered: OnceLock::new(),
            },
            parameter_binding_identity: ReceiptIdentityText::Parameter {
                identity: summary.parameter_binding_identity,
                rendered: OnceLock::new(),
            },
            basis: WorthQueryPublishedApplicationBasis::from_standing_point_read(
                summary.runtime_instance_id,
                summary.branch_name,
                summary.snapshot_id,
                summary.basis_version,
            ),
            result_count: 1,
            ordinary_work_units: 1,
            read_work: WorthQueryPublishedApplicationReadWork::standing_point_read(
                summary.projected_field_count,
            ),
            authorization_work_units: 0,
            disclosure: WorthQueryPublishedApplicationDisclosure::public_standing(),
            publication_work: WorthQueryPublishedCanonicalWork::from_owner(
                summary.publication_canonical_work,
            ),
            terminal_release: WorthQueryPublishedApplicationQueryTerminalRelease::standing_released(),
        }
    }

    pub(super) fn observation(&self) -> Option<&WorthQueryApplicationQueryObservation> {
        self.observation.get()
    }

    pub const fn inspect(&self) -> WorthQueryApplicationQueryPublicationInspection<'_> {
        WorthQueryApplicationQueryPublicationInspection::new(self)
    }

    pub(super) const fn result_count(&self) -> usize {
        self.result_count
    }
    pub(super) fn query_identity(&self) -> &str {
        self.query_identity.as_str()
    }
    pub(super) fn parameter_binding_identity(&self) -> &str {
        self.parameter_binding_identity.as_str()
    }
    pub(super) const fn basis(&self) -> &WorthQueryPublishedApplicationBasis {
        &self.basis
    }
    pub(super) const fn ordinary_work_units(&self) -> usize {
        self.ordinary_work_units
    }
    pub(super) const fn read_work(&self) -> WorthQueryPublishedApplicationReadWork {
        self.read_work
    }
    pub(super) const fn authorization_work_units(&self) -> usize {
        self.authorization_work_units
    }
    pub(super) const fn omission_posture(
        &self,
    ) -> WorthQueryPublishedApplicationQueryOmissionPosture {
        if self.disclosure.has_omissions() {
            WorthQueryPublishedApplicationQueryOmissionPosture::GovernedOmission
        } else {
            WorthQueryPublishedApplicationQueryOmissionPosture::NoOmission
        }
    }
    pub const fn disclosure(&self) -> &WorthQueryPublishedApplicationDisclosure {
        &self.disclosure
    }
    pub(super) const fn publication_work(&self) -> WorthQueryPublishedCanonicalWork {
        self.publication_work
    }
    pub(super) const fn terminal_release(
        &self,
    ) -> WorthQueryPublishedApplicationQueryTerminalRelease {
        self.terminal_release
    }
}
