//! Logical string values resolve against the dictionary of this exact pin.
use super::{funding::Funding, CollectionRead, QueryPlanDenial};
use std::cmp::Ordering;
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::{AspectValue, InternedString};

impl CollectionRead<'_> {
    pub(super) fn with_text<T>(
        &self,
        value: &InternedString,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
        inspect: impl FnOnce(&str, &mut Funding<'_, '_, '_, '_, '_, '_>) -> Result<T, QueryPlanDenial>,
    ) -> Result<T, QueryPlanDenial> {
        match value {
            InternedString::Symbol(symbol) => {
                funding.work(1)?;
                let text = (self.symbol_text)(*symbol)?.ok_or(QueryPlanDenial::Unavailable)?;
                funding.work(text.byte_len() as u64)?;
                inspect(text.as_str(), funding)
            }
            InternedString::Raw(text) => inspect(text, funding),
            InternedString::Stored(text) => inspect(text.as_str(), funding),
        }
    }

    pub(super) fn compare_values(
        &self,
        left: &AspectValue,
        right: &AspectValue,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Ordering, QueryPlanDenial> {
        match (left, right) {
            (AspectValue::String(left), AspectValue::String(right)) => {
                self.with_text(left, funding, |left, funding| {
                    self.with_text(right, funding, |right, funding| {
                        funding.work(1 + left.len().min(right.len()) as u64)?;
                        Ok(left.cmp(right))
                    })
                })
            }
            _ => {
                funding
                    .work(1 + left.semantic_byte_width().min(right.semantic_byte_width()) as u64)?;
                Ok(left.cmp(right))
            }
        }
    }

    pub(super) fn copy_ordering_value(
        &self,
        value: &AspectValue,
        memory: &mut Option<ExecutionMemoryReservation>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<AspectValue, QueryPlanDenial> {
        if let AspectValue::String(text @ InternedString::Symbol(_)) = value {
            return self.with_text(text, funding, |text, funding| {
                funding.work(1 + text.len() as u64)?;
                funding.grow(memory, text.len())?;
                Ok(AspectValue::String(InternedString::Raw(text.to_owned())))
            });
        }
        funding.work(1 + value.semantic_byte_width() as u64)?;
        funding.grow(memory, value.owned_allocation_capacity_bytes())?;
        Ok(value.clone())
    }
}
