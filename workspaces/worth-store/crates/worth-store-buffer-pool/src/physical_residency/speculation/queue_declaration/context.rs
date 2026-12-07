use worth_store_physical_format::{QueueProducerResourceShape, StoreCustodyScopeIdentity};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferPoolQueueGroupingScope {
    custody_scope: StoreCustodyScopeIdentity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BufferPoolQueueDeclarationContext {
    grouping_scope: BufferPoolQueueGroupingScope,
    flush_epoch: u64,
    resource_shape: QueueProducerResourceShape,
}

impl BufferPoolQueueGroupingScope {
    pub const fn new(custody_scope: StoreCustodyScopeIdentity) -> Self {
        Self { custody_scope }
    }

    pub const fn custody_scope(self) -> StoreCustodyScopeIdentity {
        self.custody_scope
    }
}

impl BufferPoolQueueDeclarationContext {
    pub const fn new(
        grouping_scope: BufferPoolQueueGroupingScope,
        flush_epoch: u64,
        resource_shape: QueueProducerResourceShape,
    ) -> Self {
        Self {
            grouping_scope,
            flush_epoch,
            resource_shape,
        }
    }

    pub(super) const fn grouping_scope(self) -> BufferPoolQueueGroupingScope {
        self.grouping_scope
    }

    pub(super) const fn flush_epoch(self) -> u64 {
        self.flush_epoch
    }

    pub(super) const fn resource_shape(self) -> QueueProducerResourceShape {
        self.resource_shape
    }
}
