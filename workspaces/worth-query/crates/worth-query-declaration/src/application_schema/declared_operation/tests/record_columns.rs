use super::*;
use fragment::{RecordWriteBundle, RecordWriteColumns};

impl RecordWriteBundle for AccessRow {
    type Fragment = AccessModel;
    type Entity = Record;

    fn initializable_columns<V: RecordWriteColumns<AccessModel, Record>>(visitor: V) -> V {
        visitor
            .column(select_field::<_, _, _, u64, _, _>(
                AccessModel,
                Record,
                Facts,
                "Value",
            ))
            .column(select_field::<_, _, _, u64, _, _>(
                AccessModel,
                Record,
                Facts,
                "InheritedValue",
            ))
    }

    fn writable_columns<V: RecordWriteColumns<AccessModel, Record>>(visitor: V) -> V {
        visitor.column(select_field::<_, _, _, u64, _, _>(
            AccessModel,
            Record,
            Facts,
            "Value",
        ))
    }
}

crate::worth_query_operation!(pub(super) Save for Schema, input Input;
    access {
        creates: [Record];
        init_records: [AccessRow];
        write_records: [AccessRow];
        writes: [select_field::<_, _, _, u64, _, _>(AccessModel, Record, Facts, "Value")];
    }
);

#[test]
fn bundle_writes_register_only_selected_columns_and_merge_with_explicit_writes() {
    fn writes<T: OperationWrites<Save>>() {}
    writes::<AccessRow>();
    let declaration = Schema::declaration().unwrap();
    let written: Vec<_> = declaration
        .erased()
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::OperationProgram {
                operation,
                target: ApplicationOperationProgramTarget::Write { field, .. },
            } if operation == "Save" => Some(field.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(written, ["Value"]);
    let mut initialized: Vec<_> = declaration
        .erased()
        .members()
        .iter()
        .filter_map(|member| match member {
            ApplicationSchemaMember::OperationProgram {
                operation,
                target: ApplicationOperationProgramTarget::InitializeField { field, .. },
            } if operation == "Save" => Some(field.as_str()),
            _ => None,
        })
        .collect();
    initialized.sort_unstable();
    assert_eq!(initialized, ["InheritedValue", "Value"]);
}
