#[path = "../../../../../../docs/dx-reference/cad_feature.rs"]
mod cad_feature;
#[path = "../../../../../../docs/dx-reference/todo_app.rs"]
mod todo_app;

#[test]
fn gate_zero_cad_feature_compiles_and_runs() {
    cad_feature::main();
}

#[test]
fn task_board_reference_compiles_and_runs() {
    todo_app::main();
}
