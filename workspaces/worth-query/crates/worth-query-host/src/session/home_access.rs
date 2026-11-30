//! What a session reaches its Home through: a Home it borrows, or the Home an
//! owned session lends itself for the length of one call.
use std::sync::Arc;

use worth_query_execution::facade::{
    application_installation::WorthQueryProgramApplicationRuntime,
    primary_graph::WorthQueryPrimaryGraphApplicationRuntime,
};

use crate::application_home::owned_holds::OwnedRuntimeHolds;
use crate::application_home::WorthQueryApplicationHome;
use crate::background::commit_watch::CommitWatchRegistry;

pub(crate) struct SessionHome<'home, Schema, Program> {
    home: &'home WorthQueryApplicationHome<Schema, Program>,
}

impl<Schema, Program> Clone for SessionHome<'_, Schema, Program> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Schema, Program> Copy for SessionHome<'_, Schema, Program> {}

impl<'home, Schema, Program> SessionHome<'home, Schema, Program> {
    pub(crate) const fn of_home(home: &'home WorthQueryApplicationHome<Schema, Program>) -> Self {
        Self { home }
    }

    pub(crate) fn runtime(&self) -> &'home WorthQueryProgramApplicationRuntime<Schema, Program> {
        self.home.runtime()
    }

    pub(crate) fn graph_runtime(&self) -> &'home WorthQueryPrimaryGraphApplicationRuntime<Schema> {
        self.home.runtime().runtime()
    }

    pub(crate) fn holds(&self) -> &'home Arc<OwnedRuntimeHolds> {
        &self.home.owned
    }

    pub(crate) fn commit_watch(&self) -> &'home Arc<CommitWatchRegistry> {
        &self.home.commit_watch
    }

    pub(crate) const fn home(&self) -> &'home WorthQueryApplicationHome<Schema, Program> {
        self.home
    }
}
