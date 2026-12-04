Raw primary-graph integration is not an audience capability:

```compile_fail
use worth_query_host::facade::runtime::WorthQueryExecutionRuntime;

fn cannot_extract_relational_graph(runtime: &WorthQueryExecutionRuntime) {
    let _ = runtime.retain_primary_graph_integration_handle();
}
```

```compile_fail
use worth_query_host::facade::domain::ApplicationSchema;
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphBootstrap;
use worth_query_host::facade::runtime::{
    WorthQueryExecutionInstallationAuthority, WorthQueryExecutionRuntime,
};

fn cannot_publish_broad_runtime<Schema: ApplicationSchema>(
    graph: WorthQueryPrimaryGraphBootstrap<Schema>,
    runtime: &mut WorthQueryExecutionRuntime,
    authority: &WorthQueryExecutionInstallationAuthority,
) {
    graph.publish(runtime, authority).unwrap();
}
```
