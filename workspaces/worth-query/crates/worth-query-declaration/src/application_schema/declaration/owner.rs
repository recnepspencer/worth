use super::{ApplicationSchema, ApplicationSchemaDeclaration, ApplicationSchemaDeclarationDenial};

impl<Schema: ApplicationSchema> ApplicationSchemaDeclaration<Schema> {
    /// Captures the schema owner's exact declaration and typed provenance.
    #[doc(hidden)]
    pub fn from_schema_owner() -> Result<Self, ApplicationSchemaDeclarationDenial> {
        let mut declaration = Schema::declaration()?;
        declaration.owner_declared = true;
        Ok(declaration)
    }

    #[doc(hidden)]
    pub const fn is_owner_declared(&self) -> bool {
        self.owner_declared
    }
}
