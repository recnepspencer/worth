//! Only the governed read side of a restored Home is reachable.
use super::{Core, GovernanceTx, Home};
use crate::{Error, HomeId, PrefixReport, RecoveryPoint};
use std::{marker::PhantomData, sync::Arc};

/// Source facts at the selected point and the newly published destination.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RestoreReport {
    pub prefix: PrefixReport,
    pub destination: HomeId,
    pub destination_epoch: u32,
    pub release: [u8; 32],
}

impl RestoreReport {
    pub fn point(&self) -> RecoveryPoint {
        self.prefix.point
    }
}

/// A read-only snapshot of a directory or a restored child. No session,
/// handler registry, secret, storage maintenance or driver capability.
///
/// ```compile_fail,E0599
/// fn mutate<P>(snapshot: worth_query_host::IsolatedHome<P>) {
///     snapshot.checkpoint();
/// }
/// ```
/// ```compile_fail,E0599
/// fn write<P>(snapshot: worth_query_host::IsolatedHome<P>, actor: worth_query_decl::EntityId) {
///     snapshot.session(actor);
/// }
/// ```
/// Branch mutations require the session branch handle.
/// ```compile_fail,E0599
/// fn branches<P>(snapshot: &worth_query_host::IsolatedHome<P>) {
///     snapshot.branches();
/// }
/// ```
pub struct IsolatedHome<P> {
    pub(crate) home: Home<P>,
}

impl<P: worth_query_decl::WorthProgram> IsolatedHome<P> {
    pub(crate) fn new(core: Arc<Core>) -> Self {
        Self {
            home: Home {
                core,
                schedules: Arc::default(),
                program: PhantomData,
            },
        }
    }

    /// Trusted host access to the selected governance root, including
    /// keyed records. Only read methods exist on this attempt. As with
    /// [`Home::govern_read`], keep it out of principal-facing handlers.
    ///
    /// ```compile_fail,E0599
    /// use worth_query_decl::EntityId;
    /// use worth_query_host::{Error, IsolatedHome};
    /// fn register<P: worth_query_decl::WorthProgram>(home: &IsolatedHome<P>) -> Result<EntityId, Error> {
    ///     home.govern_read(|g| g.set_principal(b"new", true))
    /// }
    /// ```
    /// ```compile_fail,E0599
    /// use worth_query_host::{Error, Grant, IsolatedHome};
    /// fn grant<P: worth_query_decl::WorthProgram>(home: &IsolatedHome<P>, grant: &Grant) -> Result<(), Error> {
    ///     home.govern_read(|g| g.grant(grant))
    /// }
    /// ```
    pub fn govern_read<R, E: From<Error>>(
        &self,
        read: impl FnOnce(&mut GovernanceTx<'_, P, false>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.home.govern_read(read)
    }

    pub fn close(self) -> Result<(), Error> {
        self.home.close()
    }
}
