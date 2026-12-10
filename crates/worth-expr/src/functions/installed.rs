//! One installed function: exact signature, checked body, and identity.

use std::sync::Arc;

use crate::identity::{CalleeIdentity, ExpressionProgramIdentity};
use crate::program::ExpressionProgram;
use crate::source_map::ExpressionSourceMap;
use crate::types::{ExpressionType, ExpressionTypeName};

/// One installed function: exact signature, checked body, and identity.
#[derive(Debug)]
pub struct InstalledExpressionFunction {
    name: ExpressionTypeName,
    parameters: Box<[(Box<str>, ExpressionType)]>,
    result: ExpressionType,
    program: ExpressionProgram,
    closure: Box<[Arc<InstalledExpressionFunction>]>,
    identity: ExpressionProgramIdentity,
    expanded_instructions: u64,
    call_depth: u32,
    /// The widest bus in the body or any callee.
    bit_width: u32,
}

/// The checked facts installation assembles into one function.
pub(crate) struct InstalledFunctionParts {
    pub(crate) name: ExpressionTypeName,
    pub(crate) parameters: Box<[(Box<str>, ExpressionType)]>,
    pub(crate) result: ExpressionType,
    pub(crate) program: ExpressionProgram,
    pub(crate) closure: Box<[Arc<InstalledExpressionFunction>]>,
    pub(crate) identity: ExpressionProgramIdentity,
    pub(crate) expanded_instructions: u64,
    pub(crate) call_depth: u32,
    pub(crate) bit_width: u32,
}

impl InstalledExpressionFunction {
    /// The qualified function name.
    pub fn name(&self) -> &str {
        self.name.name()
    }

    /// The semantic version; a meaning change is a new version.
    pub fn version(&self) -> u32 {
        self.name.version()
    }

    /// Parameter names and types in declared order.
    pub fn parameters(&self) -> &[(Box<str>, ExpressionType)] {
        &self.parameters
    }

    pub fn result(&self) -> &ExpressionType {
        &self.result
    }

    /// Canonical meaning of the body, including its function closure.
    pub fn identity(&self) -> &ExpressionProgramIdentity {
        &self.identity
    }

    /// The body's origins in its own authored source.
    pub fn source_map(&self) -> ExpressionSourceMap {
        ExpressionSourceMap::new(
            self.program
                .nodes()
                .iter()
                .map(|node| node.origin)
                .collect(),
        )
    }

    /// Direct installed callees in canonical closure order.
    pub fn functions(&self) -> impl ExactSizeIterator<Item = &Arc<InstalledExpressionFunction>> {
        self.closure.iter()
    }

    pub(crate) fn assemble(parts: InstalledFunctionParts) -> Self {
        let InstalledFunctionParts {
            name,
            parameters,
            result,
            program,
            closure,
            identity,
            expanded_instructions,
            call_depth,
            bit_width,
        } = parts;
        Self {
            name,
            parameters,
            result,
            program,
            closure,
            identity,
            expanded_instructions,
            call_depth,
            bit_width,
        }
    }

    pub(crate) fn program(&self) -> &ExpressionProgram {
        &self.program
    }

    pub(crate) fn expanded_instructions(&self) -> u64 {
        self.expanded_instructions
    }

    pub(crate) fn call_depth(&self) -> u32 {
        self.call_depth
    }

    pub(crate) fn bit_width(&self) -> u32 {
        self.bit_width
    }

    /// What a caller's identity covers of this function. Its field order is
    /// canonical closure order: name, then version, then body digest.
    pub(crate) fn callee_identity(&self) -> CalleeIdentity<'_> {
        CalleeIdentity {
            name: self.name(),
            version: self.version(),
            digest: self.identity.digest(),
        }
    }
}
