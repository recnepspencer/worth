use worth_query_execution::facade::primary_graph::WorthQueryApplicationQueryAccessReceipt;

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
    observation: Option<
        worth_query_execution::facade::causal_inspection::WorthQueryApplicationQueryObservation,
    >,
    query_identity: [u8; 64],
    parameter_binding_identity: [u8; 64],
    basis: WorthQueryPublishedApplicationBasis,
    principal_sequence: Option<worth_runtime_world::facade::SubstrateSeq>,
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
        observation: Option<
            worth_query_execution::facade::causal_inspection::WorthQueryApplicationQueryObservation,
        >,
    ) -> Self {
        if terminal.is_row_disclosed() {
            return super::disclosure::row_receipt(terminal);
        }
        let disclosure = WorthQueryPublishedApplicationDisclosure::capture(terminal.disclosure());
        Self {
            observation,
            query_identity: terminal.query_identity().digest().render_hex_bytes(),
            parameter_binding_identity: terminal.parameter_binding_identity().render_hex_bytes(),
            basis: WorthQueryPublishedApplicationBasis::capture(terminal),
            principal_sequence: terminal.principal_sequence(),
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

    pub(super) fn for_row_disclosure(
        terminal: &WorthQueryApplicationQueryAccessReceipt,
        disclosure: WorthQueryPublishedApplicationDisclosure,
    ) -> Self {
        let read_work = WorthQueryPublishedApplicationReadWork::disclosed_projection(terminal);
        Self {
            observation: None,
            query_identity: terminal.query_identity().digest().render_hex_bytes(),
            parameter_binding_identity: terminal.parameter_binding_identity().render_hex_bytes(),
            basis: WorthQueryPublishedApplicationBasis::withheld(),
            principal_sequence: terminal.principal_sequence(),
            result_count: terminal.result_count(),
            ordinary_work_units: read_work.total_work_units(),
            read_work,
            authorization_work_units: 0,
            disclosure,
            publication_work: WorthQueryPublishedCanonicalWork::from_owner(
                worth_query_installation::facade::WorthQueryCanonicalWorkEvidence::zero(),
            ),
            terminal_release: WorthQueryPublishedApplicationQueryTerminalRelease::withheld(),
        }
    }

    pub(super) fn observation(
        &self,
    ) -> Option<
        &worth_query_execution::facade::causal_inspection::WorthQueryApplicationQueryObservation,
    > {
        self.observation.as_ref()
    }

    /// Global registry revision used to admit the reader.
    pub const fn principal_sequence(&self) -> Option<worth_runtime_world::facade::SubstrateSeq> {
        self.principal_sequence
    }

    pub const fn inspect(&self) -> WorthQueryApplicationQueryPublicationInspection<'_> {
        WorthQueryApplicationQueryPublicationInspection::new(self)
    }

    pub(super) const fn result_count(&self) -> usize {
        self.result_count
    }
    pub(super) fn query_identity(&self) -> &str {
        std::str::from_utf8(&self.query_identity).expect("hex digits are UTF-8")
    }
    pub(super) fn parameter_binding_identity(&self) -> &str {
        std::str::from_utf8(&self.parameter_binding_identity).expect("hex digits are UTF-8")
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
