//! The shipped Home and Session spine that Semantic Git handles hang from.

use crate::{BranchSession, HomeBranches, ProductBranch, SessionBranches};
use std::convert::Infallible;
use std::marker::PhantomData;

/// An authored program and the schema it installs.
pub trait InstallableProgram: 'static {
    type Schema: 'static;
}

/// An authored edit of one program.
pub trait Edit<P: InstallableProgram> {}

/// An authored edit that repairs a merged state of one schema.
pub trait CorrectiveEdit<Schema> {}

/// An open, program-typed Home.
pub struct Home<P: InstallableProgram> {
    pub(crate) issued: Infallible,
    program: PhantomData<P>,
}

/// One principal's loan of a Home or fork.
pub struct Session<'home, P: InstallableProgram> {
    pub(crate) issued: Infallible,
    home: PhantomData<&'home Home<P>>,
}

/// An authenticated external principal.
pub struct Principal {
    _issued: Infallible,
}

/// Proof that the caller may act on a fork it holds.
pub struct AuthContext {
    _issued: Infallible,
}

/// Deadline and cancellation of one request.
pub struct RequestScope {
    _issued: Infallible,
}

/// A compiled transition from one program to its successor.
pub struct MigrationPlan<From: InstallableProgram, To: InstallableProgram> {
    _issued: Infallible,
    programs: PhantomData<(From, To)>,
}

impl<P: InstallableProgram> Home<P> {
    pub fn session(&self, _principal: &Principal) -> Session<'_, P> {
        match self.issued {}
    }

    pub fn branches(&self) -> HomeBranches<'_, P> {
        match self.issued {}
    }
}

impl<'home, P: InstallableProgram> Session<'home, P> {
    pub fn branches(&self) -> SessionBranches<'_, P> {
        match self.issued {}
    }

    /// Target a branch for the returned handle's operations.
    pub fn on_branch<'session>(
        &'session self,
        _branch: &'session ProductBranch<P>,
    ) -> BranchSession<'session, P> {
        match self.issued {}
    }
}
