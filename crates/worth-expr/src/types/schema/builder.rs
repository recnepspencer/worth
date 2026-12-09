//! Building a closed operand schema, one checked declaration at a time.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::{Detail, Error, SyntaxDenial};
use crate::syntax::GENERIC_INTRINSICS;
use crate::types::name::{check_qualified_name, is_identifier};
use crate::types::resolve::BUILTIN_TYPE_NAMES;
use crate::types::{ExpressionType, ExpressionTypeName};

use super::{ExpressionEnumDeclaration, ExpressionRecordDeclaration, ExpressionSchema};

impl ExpressionSchema {
    pub fn builder() -> ExpressionSchemaBuilder {
        ExpressionSchemaBuilder {
            schema: Self::default(),
            operands: BTreeMap::new(),
        }
    }
}

/// Builds an [`ExpressionSchema`], checking each declaration as it is added.
#[derive(Debug, Clone)]
pub struct ExpressionSchemaBuilder {
    schema: ExpressionSchema,
    operands: BTreeMap<Box<str>, ExpressionType>,
}

impl ExpressionSchemaBuilder {
    /// Declares a record. Field types may reference only earlier declarations.
    pub fn record<'a>(
        self,
        name: &str,
        version: u32,
        fields: impl IntoIterator<Item = (&'a str, ExpressionType)>,
    ) -> Result<Self, Error> {
        self.declare_record(name, version, fields.into_iter().collect())
    }

    fn declare_record(
        mut self,
        name: &str,
        version: u32,
        fields: Vec<(&str, ExpressionType)>,
    ) -> Result<Self, Error> {
        let name = self.nominal_name(name, version)?;
        let mut declared: Vec<(Box<str>, ExpressionType)> = Vec::new();
        let mut positions = BTreeMap::new();
        for (field, ty) in fields {
            check_member(field, positions.contains_key(field))?;
            self.schema.check_type(&ty)?;
            positions.insert(field.into(), declared.len());
            declared.push((field.into(), ty));
        }
        let key: Box<str> = name.name().into();
        let widest_bus = declared
            .iter()
            .map(|(_, ty)| self.schema.widest_bus(ty))
            .max()
            .unwrap_or(0);
        let four_valued = declared.iter().any(|(_, ty)| self.schema.four_valued(ty));
        Arc::make_mut(&mut self.schema.declarations).records.insert(
            key,
            ExpressionRecordDeclaration {
                name,
                fields: declared,
                positions,
                widest_bus,
                four_valued,
            },
        );
        Ok(self)
    }

    /// Declares an enum with at least one variant.
    pub fn enumeration<'a>(
        mut self,
        name: &str,
        version: u32,
        variants: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, Error> {
        let name = self.nominal_name(name, version)?;
        let mut declared: Vec<Box<str>> = Vec::new();
        let mut positions = BTreeMap::new();
        for variant in variants {
            check_member(variant, positions.contains_key(variant))?;
            positions.insert(variant.into(), declared.len());
            declared.push(variant.into());
        }
        if declared.is_empty() {
            return Err(Error::new(Detail::InvalidValue(
                "an enum declares at least one variant",
            )));
        }
        let key: Box<str> = name.name().into();
        Arc::make_mut(&mut self.schema.declarations).enums.insert(
            key,
            ExpressionEnumDeclaration {
                name,
                variants: declared,
                positions,
            },
        );
        Ok(self)
    }

    /// Declares an opaque nominal identifier type.
    pub fn identifier(mut self, name: &str, version: u32) -> Result<Self, Error> {
        let name = self.nominal_name(name, version)?;
        Arc::make_mut(&mut self.schema.declarations)
            .ids
            .insert(name.name().into(), name);
        Ok(self)
    }

    /// Declares a typed operand. Qualified operand names are allowed.
    pub fn operand(mut self, name: &str, ty: ExpressionType) -> Result<Self, Error> {
        check_qualified_name(name)?;
        if GENERIC_INTRINSICS.contains(&name) {
            return Err(Error::new(Detail::AmbiguousBinding(name.to_string())));
        }
        if self.operands.contains_key(name) {
            return Err(duplicate(name));
        }
        self.schema.check_type(&ty)?;
        self.operands.insert(name.into(), ty);
        Ok(self)
    }

    pub fn build(mut self) -> ExpressionSchema {
        self.schema.operands = self.operands.into_iter().collect();
        self.schema
    }

    fn nominal_name(&self, name: &str, version: u32) -> Result<ExpressionTypeName, Error> {
        let name = ExpressionTypeName::new(name, version)?;
        if BUILTIN_TYPE_NAMES.contains(&name.name()) || self.schema.nominal(name.name()).is_some() {
            return Err(duplicate(name.name()));
        }
        Ok(name)
    }
}

fn check_member(name: &str, exists: bool) -> Result<(), Error> {
    if !is_identifier(name) {
        return Err(Error::new(Detail::Syntax(SyntaxDenial::InvalidIdentifier)));
    }
    if exists {
        return Err(duplicate(name));
    }
    Ok(())
}

fn duplicate(name: &str) -> Error {
    Error::new(Detail::AmbiguousBinding(name.to_string()))
}
