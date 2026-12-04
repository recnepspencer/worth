//! The native installation's publisher mint, retained by this graph only.
use worth_proof::InstalledApplicationPublicationOwner;
use worth_relational::facade::{
    mvcc::RelationalInstalledApplicationPublicationAuthority,
    runtime::RelationalInitialSchemaInstallationReceipt,
};

/// Integration handles taken during transition preparation observe the same
/// publication authority once Native acknowledges the successor installation.
#[derive(Clone, Default)]
#[doc(hidden)]
pub(crate) enum ApplicationPublicationSlot {
    #[default]
    Unbound,
    Installed(std::sync::Arc<ApplicationPublication>),
    Transition(std::sync::Arc<std::sync::OnceLock<std::sync::Arc<ApplicationPublication>>>),
}

impl ApplicationPublicationSlot {
    pub fn as_ref(&self) -> Option<&std::sync::Arc<ApplicationPublication>> {
        match self {
            Self::Unbound => None,
            Self::Installed(publication) => Some(publication),
            Self::Transition(slot) => slot.get(),
        }
    }
}

pub struct ApplicationPublication {
    pub owner: InstalledApplicationPublicationOwner,
    pub native: RelationalInstalledApplicationPublicationAuthority,
}

impl ApplicationPublication {
    pub fn installed(receipt: &RelationalInitialSchemaInstallationReceipt) -> Self {
        let (owner, native) = receipt.issue_application_publication_owner();
        Self { owner, native }
    }
}

impl super::WorthQueryPrimaryGraph {
    /// Bootstrap owns this slot until its graph is attached to the Home.
    pub fn stage_home_transition_publication(&mut self) {
        assert!(matches!(
            self.application_publication,
            ApplicationPublicationSlot::Unbound
        ));
        self.application_publication = ApplicationPublicationSlot::Transition(Default::default());
    }
    pub fn attach_home_transition_publication(&self, publication: ApplicationPublication) {
        let ApplicationPublicationSlot::Transition(slot) = &self.application_publication else {
            unreachable!("only a staged graph attaches a transition publication");
        };
        assert!(slot.set(std::sync::Arc::new(publication)).is_ok());
    }
}

mod court_doors_for_test;

impl super::WorthQueryPrimaryGraphIntegrationHandle {
    pub fn application_publication(&self) -> Option<&std::sync::Arc<ApplicationPublication>> {
        self.application_publication.as_ref()
    }
}
