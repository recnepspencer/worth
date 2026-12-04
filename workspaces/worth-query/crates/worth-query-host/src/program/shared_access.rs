//! The installed shared scope access contract of a program-typed Home.
use worth_query_declaration::facade::application_schema::ApplicationSchemaComposition;

use super::{Home, InstallableProgram};
use crate::shared_access::{HomeSharedAccess, WorthQuerySharedAccessProgram};

impl<P: InstallableProgram + WorthQuerySharedAccessProgram<P::Schema>> Home<P>
where
    P::Schema: ApplicationSchemaComposition + 'static,
{
    pub fn shared_access(&self) -> HomeSharedAccess<'_, P::Schema, P> {
        self.home.shared_access()
    }
}
