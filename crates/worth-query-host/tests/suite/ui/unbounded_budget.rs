use worth_query_host::ExecutionBudget;

fn main() {
    let _default = ExecutionBudget::default();
    let _unlimited = ExecutionBudget::UNLIMITED;
    let _optional = ExecutionBudget::new(None, None);
}
