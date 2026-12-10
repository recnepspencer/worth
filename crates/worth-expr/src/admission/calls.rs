//! Call resolution: reserved intrinsics, closed builtins, and installed
//! functions by exact signature.

use std::sync::Arc;

use crate::builtins::Builtin;
use crate::error::{Detail, Error, ExpressionResult, Resource};
use crate::functions::InstalledExpressionFunction;
use crate::program::Op;
use crate::syntax::{NodeId, QualifiedName, TypeArgument};
use crate::types::{rounding_type, ExpressionType};
use crate::width::usize_to_u64;

use super::Checker;

impl Checker<'_> {
    pub(super) fn call(
        &mut self,
        id: NodeId,
        function: &QualifiedName,
        type_arguments: &[TypeArgument],
        arguments: &[NodeId],
    ) -> ExpressionResult<u32> {
        let Some(name) = function.single() else {
            self.no_type_arguments(id, type_arguments)?;
            return self.installed(id, function, arguments);
        };
        if let Some(result) = self.constructor(id, name, type_arguments, arguments) {
            return result;
        }
        if let Some(result) = self.width_intrinsic(id, name, type_arguments, arguments) {
            return result;
        }
        self.no_type_arguments(id, type_arguments)?;
        if let Some(result) = self.bitwise(id, name, arguments) {
            return result;
        }
        self.builtin(id, name, arguments)
    }

    /// Builtins and installed functions have exact signatures without type
    /// parameters, so a type argument cannot mean anything.
    fn no_type_arguments(
        &self,
        id: NodeId,
        type_arguments: &[TypeArgument],
    ) -> ExpressionResult<()> {
        if type_arguments.is_empty() {
            Ok(())
        } else {
            Err(self.deny(
                id,
                Detail::UnsupportedFeature("this call takes no type arguments"),
            ))
        }
    }

    fn builtin(&mut self, id: NodeId, name: &str, arguments: &[NodeId]) -> ExpressionResult<u32> {
        let children = arguments
            .iter()
            .map(|argument| self.check(*argument, None))
            .collect::<ExpressionResult<Vec<_>>>()?;
        let types: Vec<ExpressionType> = children
            .iter()
            .map(|child| self.ty(*child).cloned())
            .collect::<ExpressionResult<_>>()?;
        let Some((builtin, ty)) = builtin_signature(name, &types) else {
            let detail = if crate::builtins::is_reserved_callable(name) {
                Detail::FunctionContractMismatch {
                    function: name.to_string(),
                    reason: "no builtin signature matches the argument types",
                }
            } else {
                Detail::UnknownBinding(name.to_string())
            };
            return Err(self.deny(id, detail));
        };
        if let (Builtin::Contains, [_, probe]) = (builtin, &children[..]) {
            // List membership is element equality.
            self.implied_equality(id, name, *probe)?;
        }
        self.emit(id, Op::Builtin(builtin), ty, children)
    }

    fn installed(
        &mut self,
        id: NodeId,
        function: &QualifiedName,
        arguments: &[NodeId],
    ) -> ExpressionResult<u32> {
        let name = function.text();
        let catalog = self.context.catalog;
        self.probe(catalog.name_count())?;
        let overloads = catalog.overloads(&name).count();
        if overloads == 0 {
            return Err(self.deny(id, Detail::UnknownBinding(name)));
        }
        self.meter.charge(usize_to_u64(overloads))?;
        let candidates: Vec<(usize, &Arc<InstalledExpressionFunction>)> = catalog
            .overloads(&name)
            .filter(|(_, candidate)| candidate.parameters().len() == arguments.len())
            .collect();
        // The agreement scan below and the signature match each visit every
        // candidate parameter once.
        let scan = usize_to_u64(candidates.len()).saturating_mul(usize_to_u64(arguments.len()));
        self.meter.charge(scan.saturating_mul(2))?;
        // An argument checks against its parameter type only where every
        // same-arity overload declares that type, so the denial family for a
        // mismatch depends on the declared signatures, not on their count.
        let agreed = agreed_parameter_types(&candidates, arguments.len());
        let mut children = Vec::with_capacity(arguments.len());
        for (argument, expected) in arguments.iter().zip(agreed) {
            children.push(self.check(*argument, expected)?);
        }
        let child_types = children
            .iter()
            .map(|child| self.ty(*child))
            .collect::<ExpressionResult<Vec<_>>>()?;
        let matched = candidates.into_iter().find(|(_, candidate)| {
            child_types
                .iter()
                .zip(candidate.parameters())
                .all(|(child, (_, ty))| *child == ty)
        });
        let Some((index, callee)) = matched else {
            return Err(self.deny(
                id,
                Detail::FunctionContractMismatch {
                    function: name,
                    reason: "no installed signature matches the argument types",
                },
            ));
        };
        // Program call nodes address the catalog with 32-bit indices.
        let call = u32::try_from(index)
            .map_err(|_| Error::resource(Resource::CatalogEntries, u64::from(u32::MAX)))?;
        self.functions.insert(index, callee);
        self.emit(id, Op::Call(call), callee.result().clone(), children)
    }
}

/// Per argument position, the parameter type every candidate declares there,
/// or `None` where candidates disagree or there are none.
fn agreed_parameter_types<'f>(
    candidates: &[(usize, &'f Arc<InstalledExpressionFunction>)],
    arity: usize,
) -> Vec<Option<&'f ExpressionType>> {
    let Some(((_, first), rest)) = candidates.split_first() else {
        return vec![None; arity];
    };
    let mut agreed: Vec<Option<&ExpressionType>> =
        first.parameters().iter().map(|(_, ty)| Some(ty)).collect();
    for (_, candidate) in rest {
        for (slot, (_, ty)) in agreed.iter_mut().zip(candidate.parameters()) {
            if slot.is_some_and(|agreed| agreed != ty) {
                *slot = None;
            }
        }
    }
    agreed
}

/// The closed numeric, option, string, and collection builtin signatures.
fn builtin_signature(name: &str, types: &[ExpressionType]) -> Option<(Builtin, ExpressionType)> {
    use ExpressionType as T;
    let integer = |ty: &T| matches!(ty, T::Integer(_));
    let summable = |ty: &T| {
        matches!(
            ty,
            T::Integer(_) | T::Float32 | T::Float64 | T::Decimal | T::Quantity(_)
        )
    };
    let signed = |ty: &T| {
        if let T::Integer(integer) = ty {
            integer.is_signed()
        } else {
            summable(ty)
        }
    };
    let rounding = rounding_type();
    Some(match (name, types) {
        ("min" | "max", [T::List(element)]) if element.is_ordered() => {
            let builtin = if name == "min" {
                Builtin::MinOf
            } else {
                Builtin::MaxOf
            };
            (builtin, T::Option(element.clone()))
        }
        ("min" | "max", [a, b]) if a == b && a.is_ordered() => {
            let builtin = if name == "min" {
                Builtin::Min
            } else {
                Builtin::Max
            };
            (builtin, a.clone())
        }
        ("abs", [a]) if signed(a) => (Builtin::Abs, a.clone()),
        ("clamp", [x, low, high]) if x == low && x == high && x.is_ordered() => {
            (Builtin::Clamp, x.clone())
        }
        ("sqrt", [a]) if a.is_float() => (Builtin::Sqrt, a.clone()),
        ("sqrt", [T::Quantity(dimension)]) => {
            (Builtin::Sqrt, T::Quantity(dimension.square_root()?))
        }
        ("near", [a, b, tolerance, T::Float64])
            if a == b && a == tolerance && matches!(a, T::Float64 | T::Quantity(_)) =>
        {
            (Builtin::Near, T::Bool)
        }
        ("sum", [T::List(element)]) if summable(element) => (Builtin::Sum, (**element).clone()),
        ("decimal_div", [T::Decimal, T::Decimal, scale, mode])
            if integer(scale) && *mode == rounding =>
        {
            (Builtin::DecimalDiv, T::Decimal)
        }
        ("quantize", [T::Decimal, scale, mode]) if integer(scale) && *mode == rounding => {
            (Builtin::Quantize, T::Decimal)
        }
        ("is_some", [T::Option(_)]) => (Builtin::IsSome, T::Bool),
        ("some", [a]) => (Builtin::Some, T::option(a.clone())),
        ("unwrap", [T::Option(inner)]) => (Builtin::Unwrap, (**inner).clone()),
        (
            "length",
            [T::String | T::Bytes | T::List(_) | T::Map(..) | T::Bits(_) | T::Logic4(_)],
        ) => (Builtin::Length, T::INT64),
        ("get", [T::List(element), index]) if integer(index) => {
            (Builtin::Get, T::Option(element.clone()))
        }
        ("get", [T::Map(key, value), probe]) if **key == *probe => {
            (Builtin::Get, T::Option(value.clone()))
        }
        ("contains", [T::List(element), probe]) if **element == *probe => {
            (Builtin::Contains, T::Bool)
        }
        ("contains", [T::Map(key, _), probe]) if **key == *probe => (Builtin::Contains, T::Bool),
        ("contains", [T::String, T::String] | [T::Bytes, T::Bytes]) => (Builtin::Contains, T::Bool),
        ("entries", [T::Map(key, value)]) => (
            Builtin::Entries,
            T::list(T::MapEntry(key.clone(), value.clone())),
        ),
        ("starts_with" | "ends_with", [T::String, T::String] | [T::Bytes, T::Bytes]) => {
            let builtin = if name == "starts_with" {
                Builtin::StartsWith
            } else {
                Builtin::EndsWith
            };
            (builtin, T::Bool)
        }
        ("contains_ignore_ascii_case", [T::String, T::String]) => {
            (Builtin::ContainsIgnoreAsciiCase, T::Bool)
        }
        ("starts_with_ignore_ascii_case", [T::String, T::String]) => {
            (Builtin::StartsWithIgnoreAsciiCase, T::Bool)
        }
        ("ends_with_ignore_ascii_case", [T::String, T::String]) => {
            (Builtin::EndsWithIgnoreAsciiCase, T::Bool)
        }
        ("slice", [text @ (T::String | T::Bytes), low, high]) if integer(low) && integer(high) => {
            (Builtin::Substring, T::option(text.clone()))
        }
        _ => return None,
    })
}
