#![recursion_limit = "32"]
#![forbid(unsafe_code)]

use worth_relational::facade;

fn assert_thread_safe<T: Send + Sync>() {}

fn main() {
    assert_thread_safe::<facade::change_source::RelationalMemoryClose>();
    assert_thread_safe::<facade::change_source::RelationalMemoryCloseRefused>();
    assert_thread_safe::<facade::change_source::RelationalRuntimeHandle>();
    assert_thread_safe::<facade::change_source::RetiredMemoryRelationalAllocation>();
    assert_thread_safe::<facade::change_source::RetiredRelationalRuntimeHandleAlias>();
    assert_thread_safe::<facade::runtime::PreparedRelationalRuntimeClose>();
    assert_thread_safe::<facade::runtime::PreparedRelationalSourceClose>();
    assert_thread_safe::<facade::runtime::RelationalPublicationCompanionCustody>();
    assert_thread_safe::<facade::runtime::RelationalPublicationRegistryCustody>();
    assert_thread_safe::<facade::runtime::RelationalRuntime>();
    assert_thread_safe::<facade::runtime::RelationalRuntimeBuilder>();
    assert_thread_safe::<facade::runtime::RelationalRuntimeCloseRefused>();
    assert_thread_safe::<facade::runtime::RelationalRuntimeDefinition>();
    assert_thread_safe::<facade::runtime::RelationalSourceClose>();
    assert_thread_safe::<facade::runtime::SnapshotAuthority>();
    assert_thread_safe::<facade::runtime::VisibilityRetentionAuthority>();
}
