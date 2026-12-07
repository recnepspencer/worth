//! Global records read at one revision while a head move is judged.
//!
//! No principal is involved: the Home's own cross-branch invariants read the
//! declared global fields they reduce against, at the revision current when
//! the head move is admitted.
use super::engine::{CrossBranchGlobalPort, GlobalJudge};
use std::collections::HashMap;
use std::sync::Arc;
use worth_foundational::facade::{
    AspectFieldLocator, AspectValue, ContractValidatedAspectValueView,
};
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchFieldDenial, CrossBranchGlobal, CrossBranchGlobalSource,
    CrossBranchInvariantRefusal, EntityId,
};
use worth_runtime_world::facade::{GlobalRelationalRead, GlobalRelationalWorld};

/// A declared global field: where it is stored, and its unique index if any.
pub struct GlobalField {
    pub locator: AspectFieldLocator,
    pub kind: worth_relational::facade::identity::KindId,
    pub index: Option<worth_relational::facade::indexes::DerivedIndexId>,
}

/// Declared global fields by `(entity, aspect, field)`.
pub(crate) type GlobalFields = HashMap<(String, String, String), GlobalField>;
type Locators = GlobalFields;

/// The Home's global revision, as cross-branch invariants read it.
pub struct GlobalCrossBranchReads {
    // Only read-only snapshots are opened, so an unwinding judge cannot leave
    // the world observably changed. Weak: the Home alone owns its world and
    // must be able to close it while the projection remains installed.
    world: std::panic::AssertUnwindSafe<std::sync::Weak<GlobalRelationalWorld>>,
    fields: Locators,
    budget: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
}

impl GlobalCrossBranchReads {
    /// Reads `world` through its declared `fields`, maintaining unique field
    /// indexes within `budget` before a lookup.
    pub fn new(
        world: &Arc<GlobalRelationalWorld>,
        fields: GlobalFields,
        budget: worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
    ) -> Arc<Self> {
        Arc::new(Self {
            world: std::panic::AssertUnwindSafe(Arc::downgrade(world)),
            fields,
            budget,
        })
    }
}

impl std::fmt::Debug for GlobalCrossBranchReads {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("GlobalCrossBranchReads")
            .finish_non_exhaustive()
    }
}

impl CrossBranchGlobalPort for GlobalCrossBranchReads {
    fn reads(&self, world: &GlobalRelationalWorld) -> bool {
        std::ptr::eq(self.world.as_ptr(), world)
    }

    /// Judges on a scoped worker: the admitting thread holds its own
    /// execution lease, and these bounded read-only global reads are charged
    /// to an owner-local request rather than nested inside it.
    fn with_global(&self, judge: &mut GlobalJudge<'_>) -> Result<(), CrossBranchInvariantRefusal> {
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let unavailable = || CrossBranchInvariantRefusal {
                        code: "global_revision_unavailable",
                        detail: "the global revision could not be opened".to_owned(),
                    };
                    let world = self.world.upgrade().ok_or_else(unavailable)?;
                    let selected = world.snapshot().map_err(|_| CrossBranchInvariantRefusal {
                        code: "global_revision_unavailable",
                        detail: "the global revision could not be opened".to_owned(),
                    })?;
                    judge(&CrossBranchGlobal::new(&Selected {
                        selected,
                        fields: &self.fields,
                        budget: &self.budget,
                    }))
                })
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }
}

struct Selected<'a> {
    selected: GlobalRelationalRead<'a>,
    fields: &'a Locators,
    budget: &'a worth_relational::facade::indexes::DerivedIndexMaintenanceBudget,
}

impl CrossBranchGlobalSource for Selected<'_> {
    fn value(
        &self,
        entity: EntityId,
        kind: &str,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
        let locator = &self.field(kind, aspect, field)?.locator;
        let host = bounded_host();
        let request = worth_execution::ExecutionRequest::serial(&host);
        let native = worth_relational::facade::identity::EntityId::new(
            worth_relational::facade::identity::PartitionId::new(entity.partition_id.as_u32()),
            entity.local_slot.as_u64(),
            entity.generation.as_u32(),
        );
        let read = self
            .selected
            .visibility()
            .read_exact_entity_state(&request, native, |_, state| {
                let value = state.and_then(|state| state.get(locator.aspect().aspect_key()))?;
                match value.view() {
                    ContractValidatedAspectValueView::Scalar(value) => Some(value.clone()),
                    ContractValidatedAspectValueView::Struct(fields) => locator
                        .field_path()
                        .fields()
                        .first()
                        .and_then(|key| fields.get(key))
                        .cloned(),
                }
            })
            .map_err(|_| CrossBranchFieldDenial::Unavailable("global field"))?;
        Ok(read.flatten())
    }

    fn find(
        &self,
        kind: &str,
        aspect: &str,
        field: &str,
        value: &AspectValue,
    ) -> Result<Option<EntityId>, CrossBranchFieldDenial> {
        use worth_relational::facade::indexes::{
            BoundedEntityFieldSelectedLookup, BoundedIndexParityMode,
        };
        let declared = self.field(kind, aspect, field)?;
        let index = declared.index.ok_or(CrossBranchFieldDenial::Unavailable(
            "global field is not unique",
        ))?;
        let host = bounded_host();
        let request = worth_execution::ExecutionRequest::serial(&host);
        let unavailable = |_| CrossBranchFieldDenial::Unavailable("global field index");
        self.selected
            .ensure_field_index(index, *self.budget, &request)
            .map_err(unavailable)?;
        let lookup = BoundedEntityFieldSelectedLookup::new(
            self.selected.visibility(),
            index,
            declared.kind,
            &declared.locator,
            value,
            2,
        );
        let found = self
            .selected
            .lookup_field(lookup, BoundedIndexParityMode::Production, &request)
            .map_err(|_| CrossBranchFieldDenial::Unavailable("global field lookup"))?;
        match (found.candidate_entity_ids(), found.overflowed()) {
            ([], false) => Ok(None),
            ([entity], false) => Ok(Some(EntityId::new(
                worth_foundational::facade::PartitionId(entity.partition_value()),
                entity.local_slot_value(),
                entity.generation_value(),
            ))),
            _ => Err(CrossBranchFieldDenial::InvalidValue(
                "global field is not unique",
            )),
        }
    }
}

impl Selected<'_> {
    fn field(
        &self,
        kind: &str,
        aspect: &str,
        field: &str,
    ) -> Result<&GlobalField, CrossBranchFieldDenial> {
        self.fields
            .get(&(kind.to_owned(), aspect.to_owned(), field.to_owned()))
            .ok_or(CrossBranchFieldDenial::Unavailable(
                "undeclared global field",
            ))
    }
}

/// An owner-local bounded read: an admitted head move carries no request.
fn bounded_host() -> worth_execution::SerialRequest {
    worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(Some(1 << 20)),
        worth_execution::CancellationToken::new(),
        None,
    )
}

/// A Home declaring no global records: every global read finds nothing.
#[derive(Debug)]
pub struct NoGlobalRecords;

impl CrossBranchGlobalPort for NoGlobalRecords {
    fn reads(&self, _: &GlobalRelationalWorld) -> bool {
        false
    }

    fn with_global(&self, judge: &mut GlobalJudge<'_>) -> Result<(), CrossBranchInvariantRefusal> {
        judge(&CrossBranchGlobal::new(self))
    }
}

impl CrossBranchGlobalSource for NoGlobalRecords {
    fn value(
        &self,
        _: EntityId,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
        Ok(None)
    }

    fn find(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: &AspectValue,
    ) -> Result<Option<EntityId>, CrossBranchFieldDenial> {
        Ok(None)
    }
}
