//! Installation of expression functions into a catalog.
//!
//! Function bodies are checked expression programs over typed parameters and
//! previously installed functions, so the call graph is acyclic by
//! construction. Each function carries its expanded instruction count and call
//! depth, so callers check expansion before anything is flattened.

use std::collections::BTreeSet;

use crate::admission::{check_tree, AdmissionContext, Scope};
use crate::draft::ExpressionDraft;
use crate::error::{Detail, Error, ExpressionResult, Resource, SyntaxDenial};
use crate::functions::{
    ExpressionFunctionCatalog, InstalledExpressionFunction, InstalledFunctionParts,
};
use crate::identity::{derive_identity, IdentityInputs};
use crate::profile::{check_limit, ExpressionProfile};
use crate::syntax::GENERIC_INTRINSICS;
use crate::types::{is_identifier, ExpressionSchema, ExpressionType, ExpressionTypeName};
use crate::width::usize_to_u64;

impl ExpressionFunctionCatalog {
    /// Starts a catalog over `schema`'s type declarations; its operands are
    /// not visible to function bodies.
    pub fn builder(
        schema: &ExpressionSchema,
        profile: ExpressionProfile,
    ) -> ExpressionFunctionCatalogBuilder {
        ExpressionFunctionCatalogBuilder {
            catalog: Self::over_declarations(schema),
            profile,
        }
    }
}

/// Installs functions one at a time, each admitted against those before it.
#[derive(Debug, Clone)]
pub struct ExpressionFunctionCatalogBuilder {
    catalog: ExpressionFunctionCatalog,
    profile: ExpressionProfile,
}

/// A function to install: qualified versioned name, exact signature, body.
#[derive(Debug, Clone)]
// v2-guard: plain-data
pub struct ExpressionFunctionDeclaration {
    pub name: ExpressionTypeName,
    pub parameters: Vec<(Box<str>, ExpressionType)>,
    pub result: ExpressionType,
    pub body: ExpressionDraft,
}

impl ExpressionFunctionCatalogBuilder {
    /// Admits and installs one function. A denial leaves the catalog as it was.
    pub fn install(&mut self, declaration: ExpressionFunctionDeclaration) -> ExpressionResult<()> {
        let ExpressionFunctionDeclaration {
            name,
            parameters,
            result,
            body,
        } = declaration;
        let catalog = &self.catalog;
        let profile = &self.profile;
        check_limit(
            profile,
            Resource::CatalogEntries,
            usize_to_u64(catalog.len()) + 1,
        )?;
        check_signature(catalog, &name, &parameters, &result)?;
        let context = AdmissionContext {
            schema: catalog.schema(),
            catalog,
            profile,
        };
        body.check_within(profile)?;
        let checked = check_tree(
            body.tree(),
            &context,
            Scope::Parameters(&parameters),
            Some(&result),
        )?;
        let identity = derive_identity(IdentityInputs {
            program: &checked.program,
            slots: parameters.iter().map(|(_, ty)| (None, ty)).collect(),
            closure: checked
                .closure
                .iter()
                .map(|callee| callee.callee_identity())
                .collect(),
            schema: catalog.schema(),
            profile,
        })?;
        let function = InstalledExpressionFunction::assemble(InstalledFunctionParts {
            name,
            parameters: parameters.into_boxed_slice(),
            result,
            program: checked.program,
            closure: checked.closure,
            identity,
            expanded_instructions: checked.expanded_instructions,
            call_depth: checked.call_depth,
            bit_width: checked.bit_width,
        });
        self.catalog.insert(function);
        Ok(())
    }

    pub fn build(self) -> ExpressionFunctionCatalog {
        self.catalog
    }
}

/// Names are qualified; parameters are unique identifiers over declared
/// types; overloads differ in parameter types, never in version alone.
fn check_signature(
    catalog: &ExpressionFunctionCatalog,
    name: &ExpressionTypeName,
    parameters: &[(Box<str>, ExpressionType)],
    result: &ExpressionType,
) -> ExpressionResult<()> {
    if !name.name().contains("::") {
        return Err(Error::new(Detail::UnsupportedFeature(
            "installed function names are qualified, such as `domain::function`",
        )));
    }
    let mut seen = BTreeSet::new();
    for (parameter, ty) in parameters {
        if !is_identifier(parameter) {
            return Err(Error::new(Detail::Syntax(SyntaxDenial::InvalidIdentifier)));
        }
        // Like schema operands, parameters cannot take generic intrinsic
        // names, which would read ambiguously as `name<...>(...)` calls.
        if !seen.insert(&**parameter) || GENERIC_INTRINSICS.contains(&&**parameter) {
            return Err(Error::new(Detail::AmbiguousBinding(parameter.to_string())));
        }
        catalog.schema().check_type(ty)?;
    }
    catalog.schema().check_type(result)?;
    let conflicting = catalog.overloads(name.name()).any(|(_, existing)| {
        let existing = existing.parameters();
        existing.len() == parameters.len()
            && existing
                .iter()
                .zip(parameters)
                .all(|((_, a), (_, b))| a == b)
    });
    if conflicting {
        return Err(Error::new(Detail::AmbiguousBinding(
            name.name().to_string(),
        )));
    }
    Ok(())
}
