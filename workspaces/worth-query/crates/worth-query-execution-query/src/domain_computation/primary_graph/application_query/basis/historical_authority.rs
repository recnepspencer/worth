use std::marker::PhantomData;

use super::super::resource_lifecycle::WorthQueryApplicationBasisLease;
use crate::domain_computation::primary_graph::WorthQueryApplicationCommitReceipt;
use worth_relational::facade::history::RelationalCommitReceipt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationHistoricalRead {
    source: WorthQueryApplicationHistoricalReadSource,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationHistoricalReadSource {
    ApplicationCommit {
        provider_runtime_instance_id: u64,
        commit: RelationalCommitReceipt,
        descriptor: worth_relational::facade::branch::RelationalBranchBasisDescriptor,
        retention: WorthQueryApplicationHistoricalRetention,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryApplicationHistoricalRetention {
    OwnerLifecycle,
}

impl WorthQueryApplicationHistoricalRead {
    pub fn at_application_commit(receipt: &WorthQueryApplicationCommitReceipt) -> Self {
        Self {
            source: WorthQueryApplicationHistoricalReadSource::ApplicationCommit {
                provider_runtime_instance_id: receipt.provider_runtime_instance_id(),
                commit: receipt.commit_reference().clone(),
                descriptor: receipt.basis_descriptor().clone(),
                retention: WorthQueryApplicationHistoricalRetention::OwnerLifecycle,
            },
        }
    }

    pub(crate) fn into_source(self) -> WorthQueryApplicationHistoricalReadSource {
        self.source
    }
}

/// Move-only Query authority for one exact historical application snapshot.
pub struct WorthQueryApplicationHistoricalBasis<Schema> {
    pub(crate) lease: WorthQueryApplicationBasisLease,
    pub(crate) _schema: PhantomData<fn() -> Schema>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryApplicationHistoricalBasisReleaseReceipt {
    released: bool,
}

impl<Schema> WorthQueryApplicationHistoricalBasis<Schema> {
    pub fn version_id(&self) -> worth_relational::facade::identity::VersionId {
        self.lease.version_id()
    }

    pub fn release(self) -> WorthQueryApplicationHistoricalBasisReleaseReceipt {
        let release = self.lease.release();
        WorthQueryApplicationHistoricalBasisReleaseReceipt {
            released: release.released(),
        }
    }
}

impl WorthQueryApplicationHistoricalBasisReleaseReceipt {
    pub const fn released(&self) -> bool {
        self.released
    }
}

mod court_doors_for_test {
    use super::*;

    impl WorthQueryApplicationHistoricalRead {
        #[doc(hidden)]
        pub fn at_application_commit_for_test(
            receipt: &WorthQueryApplicationCommitReceipt,
        ) -> Self {
            Self::at_application_commit(receipt)
        }
    }

    impl<Schema> WorthQueryApplicationHistoricalBasis<Schema> {
        #[doc(hidden)]
        pub fn release_for_test(self) -> WorthQueryApplicationHistoricalBasisReleaseReceipt {
            Self::release(self)
        }
    }

    impl<Schema> WorthQueryApplicationHistoricalBasis<Schema> {
        #[doc(hidden)]
        pub fn version_id_for_test(&self) -> worth_relational::facade::identity::VersionId {
            Self::version_id(self)
        }
    }

    impl WorthQueryApplicationHistoricalBasisReleaseReceipt {
        #[doc(hidden)]
        pub fn released_for_test(&self) -> bool {
            Self::released(self)
        }
    }
}
