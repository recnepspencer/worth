//! A global record whose unique field names a projection key cannot be deleted
//! while a live branch references that key.
use super::{authorization::AuthorizedScope, GlobalQueryApplication, GlobalQueryDenial};
use std::sync::{Arc, Mutex};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_execution_query::facade::primary_graph::cross_branch::{
    CrossBranchCustody, CrossBranchCustodyDenial, CrossBranchCustodyPin,
};
use worth_runtime_world::facade::GlobalRelationalRead;

/// The installed projections whose keys name global records.
#[derive(Default)]
pub(super) struct GlobalCustody(Mutex<Vec<Arc<dyn CrossBranchCustody>>>);

impl<S> GlobalQueryApplication<S> {
    /// Places the records `custody`'s keys name in its custody. Installed
    /// with the projection, before the Home serves requests.
    pub fn register_cross_branch_custody(&self, custody: Arc<dyn CrossBranchCustody>) {
        self.custody
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(custody);
    }
}

impl<S: ApplicationSchema> GlobalQueryApplication<S> {
    /// Pins every projection key the deleted `scope` record holds into the
    /// caller's `pins`, which outlive the global write: a pin is released only
    /// after the write, even when a later pin refuses. Called under the
    /// global write, pinning never blocks, so a projection busy settling a
    /// head move refuses the deletion for a retry instead.
    pub(super) fn pin_custody(
        &self,
        request: &ExecutionRequest<'_, '_>,
        selected: &GlobalRelationalRead<'_>,
        entity: &str,
        scope: &AuthorizedScope,
        pins: &mut Vec<CrossBranchCustodyPin>,
    ) -> Result<(), GlobalQueryDenial> {
        use GlobalQueryDenial as Denial;
        let custody = self
            .custody
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        for custody in &custody {
            let Some((scope_entity, aspect, field)) = custody.key_scope_names() else {
                continue;
            };
            if scope_entity != entity {
                continue;
            }
            let column = self
                .installation
                .layout
                .field(scope_entity, aspect, field)
                .ok_or(Denial::InvalidRecord)?;
            let Some(value) = self.read_value(request, selected, scope.entity, &column.locator)?
            else {
                continue;
            };
            match custody.try_pin(&value) {
                Ok(pin) => pins.extend(pin),
                Err(CrossBranchCustodyDenial::Busy) => return Err(Denial::CrossBranchCustodyBusy),
                Err(CrossBranchCustodyDenial::Unavailable) => {
                    return Err(Denial::CrossBranchUnavailable)
                }
                Err(CrossBranchCustodyDenial::StillReferencedByBranches(count)) => {
                    return Err(Denial::StillReferencedByBranches(count))
                }
            }
        }
        Ok(())
    }
}
