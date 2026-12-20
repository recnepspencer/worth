//! A formula field: a user-authored expression stored as the field's own
//! text, beside the value it evaluates to. The source is an ordinary
//! branch cell (it merges three-way, like any text field); the evaluated
//! value is an output the commit settles whenever the source or anything
//! it reads changes, read with `PinnedSnapshot::evaluated`. A write whose
//! source does not admit over the row's fields is refused, naming the
//! span of the source at fault.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use worth_value::{TypeFingerprint, Value, ValueKind};

use super::{__DerivedFieldMarker, kind_mismatch, FieldShape, FieldType};
use crate::Error;

/// A formula evaluating to a `T`: its source text, which may start with
/// `=` as a spreadsheet formula does.
pub struct FormulaField<T> {
    source: Arc<str>,
    evaluates: PhantomData<fn() -> T>,
}

impl<T> FormulaField<T> {
    pub fn new(source: impl Into<Arc<str>>) -> Self {
        Self {
            source: source.into(),
            evaluates: PhantomData,
        }
    }

    /// The source as written.
    pub fn source(&self) -> &str {
        &self.source
    }
}

impl<T> Clone for FormulaField<T> {
    fn clone(&self) -> Self {
        Self::new(Arc::clone(&self.source))
    }
}

impl<T> PartialEq for FormulaField<T> {
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

impl<T> Eq for FormulaField<T> {}

impl<T> fmt::Debug for FormulaField<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FormulaField").field(&self.source).finish()
    }
}

impl<T> __DerivedFieldMarker for FormulaField<T> {}
impl<T: FieldType> FieldType for FormulaField<T> {
    const REFERENCE_CONTENT: crate::References = crate::References::None;
    const SHAPE: FieldShape = FieldShape::stored(ValueKind::Text);
    const IDENTITY: TypeFingerprint = TypeFingerprint::__derived_new("worth.formula", 1)
        .__derived_field("evaluates", T::IDENTITY);
    const FORMULA: Option<ValueKind> = Some(T::SHAPE.kind());

    fn to_value(self) -> Result<Value, Error> {
        Ok(Value::text(self.source))
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Text(text) = value else {
            return Err(kind_mismatch(ValueKind::Text, value));
        };
        Ok(Self::new(Arc::clone(text)))
    }
}
