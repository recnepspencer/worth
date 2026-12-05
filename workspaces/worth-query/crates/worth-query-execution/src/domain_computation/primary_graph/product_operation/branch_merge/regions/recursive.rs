//! Admit a virtual merge base only on the multiple-base merge path.
use super::*;
use crate::domain_computation::primary_graph::product_operation::branch_merge::recursive_base::{
    Crossings, RecursiveBase,
};

pub(super) struct VirtualHistory {
    base: RecursiveBase,
    crossings: Crossings,
    walked: usize,
}

impl VirtualHistory {
    pub(super) fn walked(&self) -> usize {
        self.walked
    }
}

impl MergeRegions {
    pub(in super::super) fn synthesize(
        &mut self,
        port: &RuntimeWorldBranchPort,
        execution: &ExecutionRequest<'_, '_>,
        heads: [&ProductBranchObservation; 2],
    ) -> Result<(), Denial> {
        let plan = RecursiveBase::plan(port, execution, &self.bases)?;
        let (crossings, walked) = Crossings::find(
            port,
            execution,
            &self.bases,
            [
                (heads[0].selected_commit(), &self.target[0]),
                (heads[1].selected_commit(), &self.source[0]),
            ],
        )?;
        self.virtual_history = Some(VirtualHistory {
            walked: plan.walked() + walked,
            base: plan,
            crossings,
        });
        Ok(())
    }

    pub(in super::super) fn actual_bases(&self) -> &RetainedMergeBases {
        &self.bases
    }

    pub(in super::super) fn virtual_base(&self) -> Option<&RecursiveBase> {
        Some(&self.virtual_history.as_ref()?.base)
    }

    pub(in super::super) fn crossings(&self) -> Option<[&CompositeRuntimeWorldCommit; 2]> {
        Some(
            self.virtual_history
                .as_ref()?
                .crossings
                .commits([&self.target[0], &self.source[0]]),
        )
    }
}
