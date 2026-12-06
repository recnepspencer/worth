//! Project typed record bundles through the same exact column targets as individual declarations.
use super::*;
use crate::application_schema::fragment::{Entity, RecordWriteBundle, RecordWriteColumns};

impl<Schema> ApplicationSchemaDeclarationBuilder<Schema> {
    #[doc(hidden)]
    pub fn operation_write_record_columns<O, I, Row>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
    ) -> Self
    where
        Row: RecordWriteBundle,
        <Row::Fragment as Fragment>::Truth: WriteInTruth<Branched>,
    {
        self.write_record_columns::<O, I, Row>(operation)
    }

    #[doc(hidden)]
    pub fn operation_write_record_columns_in_scope<O, I, Scope, Row>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
        _: Scope,
    ) -> Self
    where
        Scope: RecordSelection,
        Row: RecordWriteBundle,
        <Row::Fragment as Fragment>::Truth: WriteInTruth<<Scope::Fragment as Fragment>::Truth>,
    {
        self.write_record_columns::<O, I, Row>(operation)
    }

    fn write_record_columns<O, I, Row: RecordWriteBundle>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
    ) -> Self {
        Row::writable_columns(RegisterColumns {
            schema: self,
            operation: operation.name(),
            initialize_only: false,
        })
        .schema
    }

    #[doc(hidden)]
    pub fn operation_initialize_record_columns<O, I, Row>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
    ) -> Self
    where
        Row: RecordWriteBundle,
        Row::Entity: OperationCreates<O>,
        <Row::Fragment as Fragment>::Truth: WriteInTruth<Branched>,
    {
        self.initialize_record_columns::<O, I, Row>(operation)
    }

    #[doc(hidden)]
    pub fn operation_initialize_record_columns_in_scope<O, I, Scope, Row>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
        _: Scope,
    ) -> Self
    where
        Scope: RecordSelection,
        Row: RecordWriteBundle,
        Row::Entity: OperationCreates<O>,
        <Row::Fragment as Fragment>::Truth: WriteInTruth<<Scope::Fragment as Fragment>::Truth>,
    {
        self.initialize_record_columns::<O, I, Row>(operation)
    }

    fn initialize_record_columns<O, I, Row: RecordWriteBundle>(
        self,
        operation: ApplicationOperationRef<Schema, O, I>,
    ) -> Self {
        Row::initializable_columns(RegisterColumns {
            schema: self,
            operation: operation.name(),
            initialize_only: true,
        })
        .schema
    }
}

struct RegisterColumns<'a, S> {
    schema: ApplicationSchemaDeclarationBuilder<S>,
    operation: &'a str,
    initialize_only: bool,
}

impl<S, F: Fragment, E: Entity> RecordWriteColumns<F, E> for RegisterColumns<'_, S> {
    fn column<Field: RecordSelection<Fragment = F, Entity = E>>(mut self, field: Field) -> Self {
        let target = declared_column(
            &mut self.schema.member_provenance.fragments,
            field.expected_recipe(),
            self.initialize_only,
        );
        self.schema = self.schema.program(self.operation, target);
        self
    }
}
