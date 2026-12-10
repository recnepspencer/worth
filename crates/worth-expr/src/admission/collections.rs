//! List, map, and record literal typing.

use std::collections::BTreeMap;

use crate::error::{Detail, ExpressionResult};
use crate::program::{Literal, Op};
use crate::syntax::{NodeId, QualifiedName};
use crate::types::ExpressionType;

use super::Checker;

impl Checker<'_> {
    pub(super) fn list(
        &mut self,
        id: NodeId,
        items: &[NodeId],
        expected: Option<&ExpressionType>,
    ) -> ExpressionResult<u32> {
        let mut element = match expected {
            Some(ExpressionType::List(element)) => Some((**element).clone()),
            _ => None,
        };
        let mut children = Vec::with_capacity(items.len());
        for item in items {
            let child = self.check(*item, element.as_ref())?;
            if element.is_none() {
                element = Some(self.ty(child)?.clone());
            }
            children.push(child);
        }
        // Only an empty list without an expected element type stays untyped.
        let Some(element) = element else {
            return Err(self.deny(id, Detail::TypeRequired("an empty list")));
        };
        self.emit(id, Op::List, ExpressionType::list(element), children)
    }

    pub(super) fn map(
        &mut self,
        id: NodeId,
        entries: &[(NodeId, NodeId)],
        expected: Option<&ExpressionType>,
    ) -> ExpressionResult<u32> {
        let (mut key_type, mut value_type) = match expected {
            Some(ExpressionType::Map(key, value)) => {
                (Some((**key).clone()), Some((**value).clone()))
            }
            _ => (None, None),
        };
        let mut children = Vec::with_capacity(entries.len() * 2);
        for (key, value) in entries {
            let key = self.check(*key, key_type.as_ref())?;
            let key_ty = self.ty(key)?;
            if !key_ty.is_map_key() {
                return Err(self.expected_kind(id, "a String, integer, or ID map key", key));
            }
            if key_type.is_none() {
                key_type = Some(key_ty.clone());
            }
            let value = self.check(*value, value_type.as_ref())?;
            if value_type.is_none() {
                value_type = Some(self.ty(value)?.clone());
            }
            children.extend([key, value]);
        }
        // Only an empty map without an expected type stays untyped.
        let (Some(key_type), Some(value_type)) = (key_type, value_type) else {
            return Err(self.deny(id, Detail::TypeRequired("an empty map")));
        };
        self.emit(
            id,
            Op::Map,
            ExpressionType::map(key_type, value_type),
            children,
        )
    }

    /// Fields evaluate in schema order; omitted Option fields are `none`.
    pub(super) fn record(
        &mut self,
        id: NodeId,
        type_name: &QualifiedName,
        fields: &[(Box<str>, NodeId)],
    ) -> ExpressionResult<u32> {
        let name = type_name.text();
        let declaration = self
            .schema()
            .record(&name)
            .cloned()
            .ok_or_else(|| self.deny(id, Detail::UnknownBinding(name.clone())))?;
        self.probe(self.schema().nominal_count())?;
        for _ in fields {
            self.probe(declaration.fields().len())?;
        }
        let mut authored = BTreeMap::new();
        for (field, value) in fields {
            if authored.insert(&**field, *value).is_some() {
                return Err(self.deny(id, Detail::AmbiguousBinding(field.to_string())));
            }
        }
        if let Some(unknown) = authored
            .keys()
            .find(|field| declaration.field(field).is_none())
        {
            return Err(self.deny(id, Detail::UnknownBinding(unknown.to_string())));
        }
        let mut children = Vec::with_capacity(declaration.fields().len());
        for (field, ty) in declaration.fields() {
            let child = match authored.get(field) {
                Some(value) => self.check(*value, Some(ty))?,
                None if matches!(ty, ExpressionType::Option(_)) => {
                    self.literal(id, Literal::None, ty.clone())?
                }
                None => {
                    return Err(self.deny(id, Detail::MissingOperand(field.to_string())));
                }
            };
            children.push(child);
        }
        let ty = ExpressionType::Record(declaration.name().clone());
        self.emit(id, Op::Record, ty, children)
    }
}
