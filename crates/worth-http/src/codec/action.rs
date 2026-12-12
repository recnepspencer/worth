use super::{ActionCodec, Json, Scalar, WorthAction};
use std::marker::PhantomData;

/// Required scalar fields of the codec's serde record. Selectors check field
/// types at compile time; no sample values or runtime reflection are needed.
pub struct JsonRecord<T>(Fields, PhantomData<fn(&T)>);

type Fields = Vec<(&'static str, Scalar)>;

impl<T> Default for JsonRecord<T> {
    fn default() -> Self {
        Self(Vec::new(), PhantomData)
    }
}

macro_rules! field {
    ($name:ident, $ty:ty, $kind:ident) => {
        pub fn $name(mut self, key: &'static str, _: fn(&T) -> &$ty) -> Self {
            self.0.push((key, Scalar::$kind));
            self
        }
    };
}

impl<T> JsonRecord<T> {
    field!(boolean, bool, Bool);
    field!(text, String, Text);
    field!(i32, i32, I32);
    field!(u32, u32, U32);
    field!(i64, i64, Signed);
    field!(u64, u64, Unsigned);
}

/// Both records must describe exactly the serde keys on the wire.
// v2-guard: law-trait
pub trait DescribableActionCodec<A: WorthAction>: ActionCodec<A> {
    fn input() -> JsonRecord<Self::Input>;
    fn output() -> JsonRecord<Self::Output>;
}

pub struct JsonAction<A, C: ?Sized>(fn() -> ActionShape, PhantomData<fn(&C) -> A>);

impl<A: WorthAction, C: DescribableActionCodec<A>> JsonAction<A, C> {
    pub const fn of() -> Self {
        Self(
            || ActionShape {
                input: C::input().0,
                output: C::output().0,
            },
            PhantomData,
        )
    }
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct ActionShape {
    pub(crate) input: Fields,
    pub(crate) output: Fields,
}

impl ActionShape {
    pub(crate) fn of<A: WorthAction, C: ActionCodec<A>>() -> Option<Self> {
        C::JSON.map(|descriptor| (descriptor.0)())
    }

    pub(crate) fn accepts(fields: &Fields, value: &Json) -> bool {
        let Some(object) = value.as_object() else {
            return false;
        };
        object.len() == fields.len()
            && fields.iter().all(|(key, scalar)| {
                object.get(*key).is_some_and(|field| match scalar {
                    Scalar::Bool => field.is_boolean(),
                    Scalar::Text | Scalar::Decimal | Scalar::Entity => field.is_string(),
                    Scalar::I32 => field
                        .as_i64()
                        .is_some_and(|number| i32::try_from(number).is_ok()),
                    Scalar::U32 => field
                        .as_u64()
                        .is_some_and(|number| u32::try_from(number).is_ok()),
                    Scalar::Signed | Scalar::Timestamp => field.is_i64(),
                    Scalar::Unsigned => field.is_u64(),
                })
            })
    }
}
