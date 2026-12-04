use super::{Composite, ExpressionValue, Repr};

impl ExpressionValue {
    /// A conservative size of heap backing reachable from this immutable value.
    /// Shared subvalues are counted per occurrence; the inline receiver itself
    /// is excluded. This is physical retention, not semantic evaluation work.
    pub fn owned_retained_bytes(&self) -> usize {
        use crate::allocation_layout::{
            arc_bytes, arc_str_bytes, live_arc_slice_bytes, live_vec_bytes,
        };
        match &self.0 {
            Repr::String(value) => arc_str_bytes(value.len()).expect("live text layout"),
            Repr::Bytes(value) | Repr::Id(value) => live_arc_slice_bytes::<u8>(value.len()),
            Repr::Some(value) => arc_bytes::<Self>()
                .expect("live expression layout")
                .saturating_add(value.owned_retained_bytes()),
            Repr::List(value) | Repr::Map(value) | Repr::Record(value) | Repr::Entry(value) => {
                value.items.iter().fold(
                    arc_bytes::<Composite>()
                        .expect("live composite layout")
                        .saturating_add(live_vec_bytes::<Self>(value.items.len())),
                    |bytes, item| bytes.saturating_add(item.owned_retained_bytes()),
                )
            }
            Repr::Bits { limbs, .. } => live_arc_slice_bytes::<u64>(limbs.len()),
            Repr::Logic4 { value, unknown, .. } => live_arc_slice_bytes::<u64>(value.len())
                .saturating_add(live_arc_slice_bytes::<u64>(unknown.len())),
            Repr::Bool(_)
            | Repr::Integer(_)
            | Repr::Float32(_)
            | Repr::Float64(_)
            | Repr::Decimal { .. }
            | Repr::Enum(_)
            | Repr::Quantity(_)
            | Repr::Date(_)
            | Repr::None => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ExpressionValue;
    use crate::allocation_observation::{live_bytes, peak};
    use proptest::prelude::*;

    fn check_layout(length: usize) -> Result<(), TestCaseError> {
        let ((text, text_bytes), _) = peak(|| {
            let value = ExpressionValue::string("x".repeat(length));
            (value, live_bytes())
        });
        let ((bytes, byte_bytes), _) = peak(|| {
            let value = ExpressionValue::bytes(vec![1; length]);
            (value, live_bytes())
        });
        prop_assert_eq!(text.owned_retained_bytes(), text_bytes);
        prop_assert_eq!(bytes.owned_retained_bytes(), byte_bytes);
        Ok(())
    }

    #[test]
    fn text_and_byte_quotes_cover_every_alignment_edge() {
        for length in [0, 1, 7, 8, 15, 16, 24, 32, 8193] {
            check_layout(length).unwrap();
        }
    }

    proptest! {
        #[test]
        fn text_and_byte_quotes_match_allocator_layouts(length in 0usize..8194) {
            check_layout(length)?;
        }
    }
}
