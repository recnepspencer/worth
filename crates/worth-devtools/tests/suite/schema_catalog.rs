//! The catalog lists what the program declares, read from the home.

use worth_devtools::SchemaCatalog;

use super::fixture::ram_home;

#[test]
fn the_catalog_lists_declared_tables_relations_indexes_and_invariants() {
    let catalog = SchemaCatalog::of(&ram_home());
    assert_eq!((catalog.program(), catalog.version()), ("desk", 1));
    let names: Vec<&str> = catalog.tables().iter().map(|table| table.name).collect();
    assert_eq!(names, ["desk.task", "desk.attachment"]);
    let task = catalog.table("desk.task").expect("declared");
    let fields: Vec<(&str, &str, bool)> = task
        .fields
        .iter()
        .map(|f| (f.name, f.policy.as_str(), f.optional))
        .collect();
    assert_eq!(
        fields,
        [
            ("title", "Open", false),
            ("notes", "Open", true),
            ("budget", "Sensitive", false),
            ("pin", "Secret", true)
        ]
    );
    let blocks = catalog.relations().first().expect("one relation");
    assert_eq!(
        (blocks.name, blocks.from, blocks.to),
        ("desk.blocks", "desk.task", "desk.task")
    );
    assert!(
        blocks.laws.iter().any(|law| law == "Acyclic"),
        "{:?}",
        blocks.laws
    );
    let index = catalog.indexes().first().expect("one index");
    assert_eq!(
        (index.name.as_str(), index.over.as_str()),
        ("desk.tasks_by_title", "desk.task")
    );
    let rule = catalog.invariants().first().expect("one invariant");
    assert_eq!(
        (rule.name.as_str(), rule.over.as_str()),
        ("desk.titled_tasks", "desk.task")
    );
    let json = catalog.to_json();
    assert!(
        json.starts_with("{\"program\":\"desk\"") && json.contains("\"policy\":\"Secret\""),
        "{json}"
    );
}
