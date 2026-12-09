//! The immutable installed-function catalog: lookup by name over the
//! functions installed so far.
//!
//! Installation admits each body against the functions before it, so the
//! call graph is acyclic by construction.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::types::ExpressionSchema;

use super::InstalledExpressionFunction;

/// An immutable catalog of installed expression functions over one set of
/// type declarations. Expression source can select only what it contains.
#[derive(Debug, Clone)]
pub struct ExpressionFunctionCatalog {
    schema: ExpressionSchema,
    functions: Vec<Arc<InstalledExpressionFunction>>,
    by_name: BTreeMap<Box<str>, Vec<usize>>,
}

impl ExpressionFunctionCatalog {
    /// Installed functions in installation order.
    pub fn functions(&self) -> impl ExactSizeIterator<Item = &Arc<InstalledExpressionFunction>> {
        self.functions.iter()
    }

    /// An empty catalog over `schema`'s type declarations; its operands are
    /// not visible to function bodies.
    pub(crate) fn over_declarations(schema: &ExpressionSchema) -> Self {
        Self {
            schema: schema.declarations_only(),
            functions: Vec::new(),
            by_name: BTreeMap::new(),
        }
    }

    pub(crate) fn schema(&self) -> &ExpressionSchema {
        &self.schema
    }

    /// The number of installed functions.
    pub(crate) fn len(&self) -> usize {
        self.functions.len()
    }

    /// Distinct installed names: the size of the name lookup table.
    pub(crate) fn name_count(&self) -> usize {
        self.by_name.len()
    }

    /// Every overload installed under `name`, with its catalog index.
    pub(crate) fn overloads(
        &self,
        name: &str,
    ) -> impl Iterator<Item = (usize, &Arc<InstalledExpressionFunction>)> + '_ + use<'_> {
        self.by_name
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|index| Some((*index, self.function(*index)?)))
    }

    /// The function at catalog `index`, if one is installed there.
    pub(crate) fn function(&self, index: usize) -> Option<&Arc<InstalledExpressionFunction>> {
        self.functions.get(index)
    }

    /// Appends one admitted function under its name.
    pub(crate) fn insert(&mut self, function: InstalledExpressionFunction) {
        let index = self.functions.len();
        self.by_name
            .entry(function.name().into())
            .or_default()
            .push(index);
        self.functions.push(Arc::new(function));
    }
}
