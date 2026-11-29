//! Application-owned collection shaping after the installed query discloses its rows.
use super::*;
use worth_execution::{
    ExecutionArray, ExecutionRequest, ExecutionRequestArrayDenial, ExecutionRequestArrayBuilder,
    MapKernelContext, MapKernelStop, WorkCeilingDenial,
};

type Binding<S, I> = <I as ApplicationQueryIntent<S>>::Binding;
type Row<S, I> =
    <<Binding<S, I> as ApplicationQueryBinding<S>>::ResultBinding as ApplicationStructuredValueBinding>::Value;

#[derive(Debug)]
pub enum WorthQueryCollectionShapingDenial {
    Query(WorthQueryApplicationRequestQueryDenial),
    Execution(WorkCeilingDenial),
    Storage(ExecutionRequestArrayDenial),
    OrderedStorage(worth_execution::ExecutionOrderedMapDenial),
}

impl std::fmt::Display for WorthQueryCollectionShapingDenial {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Query(_) => "collection query refused",
            Self::Execution(_) => "collection shaping request stopped",
            Self::Storage(_) | Self::OrderedStorage(_) => "collection result storage refused",
        })
    }
}

impl std::error::Error for WorthQueryCollectionShapingDenial {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Query(cause) => Some(cause),
            Self::Execution(cause) => Some(cause),
            Self::Storage(_) | Self::OrderedStorage(_) => None,
        }
    }
}

use WorthQueryCollectionShapingDenial as Denial;

impl<Schema, Intent> WorthQueryApplicationQueryRequest<'_, '_, '_, Schema, Intent>
where
    Schema: ApplicationSchema,
    Intent: ApplicationQueryIntent<Schema>,
    <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::ScopeBinding:
        ApplicationQueryScopeResolution<Schema, <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::PrincipalIdentity>,
    Row<Schema, Intent>:
        WorthQueryApplicationProjection<Schema, <Binding<Schema, Intent> as ApplicationQueryBinding<Schema>>::Query>,
{
    /// Fold the disclosed collection in the order produced by the installed query.
    pub fn query_summary<Summary: Copy>(
        self,
        identity: Summary,
        mut accumulate: impl FnMut(&mut Summary, &Row<Schema, Intent>),
    ) -> Result<Summary, Denial> {
        self.shape_collection(|_, rows, control| {
            let mut summary = identity;
            for row in rows {
                checkpoint(control)?;
                accumulate(&mut summary, row);
            }
            Ok(summary)
        })
    }

    /// Calculate one derived value per disclosed row in the same query order.
    pub fn query_derived<Value: Copy>(
        self,
        mut project: impl FnMut(&Row<Schema, Intent>) -> Value,
    ) -> Result<ExecutionArray<Value>, Denial> {
        self.shape_collection(|execution, rows, control| {
            let mut output = ExecutionRequestArrayBuilder::allocate(execution, rows.len())
                .map_err(Denial::Storage)?;
            for row in rows {
                checkpoint(control)?;
                output.push(project(row)).map_err(Denial::Storage)?;
            }
            output.seal().map_err(Denial::Storage)
        })
    }

    /// Fold groups in query order and return them in ascending key order.
    pub fn query_rollup<Key: Copy + Ord, Summary: Copy>(
        self,
        identity: Summary,
        mut key: impl FnMut(&Row<Schema, Intent>) -> Key,
        mut accumulate: impl FnMut(&mut Summary, &Row<Schema, Intent>),
    ) -> Result<ExecutionArray<(Key, Summary)>, Denial> {
        self.shape_collection(|execution, rows, control| {
            let mut groups = worth_execution::ExecutionOrderedMap::default();
            for row in rows {
                checkpoint(control)?;
                let key = key(row);
                let mut summary = groups.get(&key).copied().unwrap_or(identity);
                accumulate(&mut summary, row);
                groups.insert_cloned_native_for_request(&key, &summary, execution)
                    .map_err(Denial::OrderedStorage)?;
            }
            let mut output = ExecutionRequestArrayBuilder::allocate(execution, groups.len())
                .map_err(Denial::Storage)?;
            for (key, summary) in groups.iter() {
                checkpoint(control)?;
                output.push((*key, *summary)).map_err(Denial::Storage)?;
            }
            output.seal().map_err(Denial::Storage)
        })
    }

    fn shape_collection<Output>(
        self,
        shape: impl FnOnce(
            ExecutionRequest<'_, '_>,
            &[Row<Schema, Intent>],
            &mut MapKernelContext<'_, '_>,
        ) -> Result<Output, Denial>,
    ) -> Result<Output, Denial> {
        let application = self.application;
        application
            .with_application_advancement(self.scope, |phase| {
                let execution = phase.checked_execution_request_for(application.product_runtime())
                    .map_err(|cause| Denial::Query(WorthQueryApplicationRequestQueryDenial::ExecutionRequest(cause)))?;
                let result = self.execute_in_advancement(&phase).map_err(Denial::Query)?;
                let (output, _) = execution.run_native_with_checkpoint(|control| {
                    checkpoint(control)?;
                    shape(execution, result.rows(), control)
                }).map_err(Denial::Execution)?;
                output
            })
            .map_err(|cause| Denial::Query(WorthQueryApplicationRequestQueryDenial::ExecutionRequest(cause)))?
    }
}

fn checkpoint(control: &mut MapKernelContext<'_, '_>) -> Result<(), Denial> {
    let result: Result<(), MapKernelStop> = if control.has_accounting() {
        control.checkpoint(1)
    } else {
        control.poll()
    };
    result.map_err(|cause| Denial::Execution(WorkCeilingDenial::Stopped(cause)))
}
