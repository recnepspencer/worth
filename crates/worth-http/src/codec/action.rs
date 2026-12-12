use super::{ActionCodec, Json, Scalar, WorthAction};
use std::marker::PhantomData;

/// Declare a closed serde record and its client projection together.
/// Only rename and default can change the wire contract. The caller needs
/// serde with derive enabled. Option fields accept omission and null.
///
/// ~~~
/// use worth_http::json_record;
/// json_record! { pub struct Label { #[serde(rename = "display")] pub text: String } }
/// json_record! { pub struct Edit {
///     pub label: Label,
///     pub note: Option<String>,
///     #[serde(default)] pub urgent: bool,
/// } }
/// ~~~
///
/// Unsupported field codecs cannot silently disappear from the projection.
/// ~~~compile_fail
/// use worth_http::json_record;
/// json_record! { struct Edit { label: String, extra: Vec<String> } }
/// ~~~
#[macro_export]
macro_rules! json_record {
    ($vis:vis struct $name:ident {
        $($(#[serde($attr:ident $(= $arg:literal)?)])* $fv:vis $key:ident: $ty:ty),* $(,)?
    }) => {
        #[derive(::serde::Serialize, ::serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        $vis struct $name {
            $($(#[serde($attr $(= $arg)?)])* $fv $key: $ty,)*
        }
        impl $crate::JsonRecord for $name {
            fn fields() -> Vec<$crate::JsonField> {
                vec![$({
                    let field = <$ty as $crate::JsonValue>::field(stringify!($key));
                    $(let field = $crate::json_record!(@attr field $attr $(= $arg)?);)*
                    field
                }),*]
            }
        }
        impl $crate::JsonValue for $name {
            fn field(name: &'static str) -> $crate::JsonField {
                $crate::JsonField::nested::<Self>(name)
            }
        }
    };
    (@attr $f:ident rename = $key:literal) => { $f.renamed($key) };
    (@attr $f:ident default) => { $f.defaulted() };
}

/// Macro implementation detail. Implementing this separately would
/// decouple serialization from the mounted projection.
#[doc(hidden)]
// v2-guard: law-trait
pub trait JsonRecord: serde::Serialize + serde::de::DeserializeOwned {
    fn fields() -> Vec<JsonField>;
}

#[doc(hidden)]
// v2-guard: law-trait
pub trait JsonValue {
    fn field(name: &'static str) -> JsonField;
}

#[derive(Debug, serde::Serialize)]
pub(crate) enum FieldKind {
    Scalar(Scalar),
    Record(Vec<JsonField>),
}

#[doc(hidden)]
#[derive(Debug, serde::Serialize)]
pub struct JsonField {
    pub(crate) name: &'static str,
    pub(crate) kind: FieldKind,
    pub(crate) nullable: bool,
    pub(crate) default: bool,
}

impl JsonField {
    fn new(name: &'static str, kind: FieldKind) -> Self {
        Self {
            name: name.strip_prefix("r#").unwrap_or(name),
            kind,
            nullable: false,
            default: false,
        }
    }

    #[doc(hidden)]
    pub fn nested<T: JsonRecord>(name: &'static str) -> Self {
        Self::new(name, FieldKind::Record(T::fields()))
    }

    #[doc(hidden)]
    pub fn renamed(mut self, key: &'static str) -> Self {
        self.name = key;
        self
    }

    #[doc(hidden)]
    pub fn defaulted(mut self) -> Self {
        self.default = true;
        self
    }

    pub(crate) fn optional(&self) -> bool {
        self.default || self.nullable
    }

    pub(crate) fn wide(&self) -> Option<&'static str> {
        match &self.kind {
            FieldKind::Record(fields) => fields.iter().find_map(Self::wide),
            FieldKind::Scalar(s) => s.wide().then_some(self.name),
        }
    }
}

macro_rules! scalar {
    ($ty:ty, $kind:ident) => {
        impl JsonValue for $ty {
            fn field(name: &'static str) -> JsonField {
                JsonField::new(name, FieldKind::Scalar(Scalar::$kind))
            }
        }
    };
}
scalar!(bool, Bool);
scalar!(String, Text);
scalar!(i32, I32);
scalar!(u32, U32);
scalar!(i64, Signed);
scalar!(u64, Unsigned);

impl<T: JsonValue> JsonValue for Option<T> {
    fn field(name: &'static str) -> JsonField {
        let mut field = T::field(name);
        field.nullable = true;
        field
    }
}

pub struct JsonAction<A, C: ?Sized>(fn(bool) -> ActionShape, PhantomData<fn(&C) -> A>);

impl<A: WorthAction, C: ActionCodec<A>> JsonAction<A, C>
where
    C::Input: JsonRecord,
    C::Output: JsonRecord,
{
    pub const fn of() -> Self {
        Self(
            |conditional| ActionShape {
                input: C::Input::fields(),
                output: C::Output::fields(),
                conditional,
            },
            PhantomData,
        )
    }
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct ActionShape {
    pub(crate) input: Vec<JsonField>,
    pub(crate) output: Vec<JsonField>,
    pub(crate) conditional: bool,
}

impl ActionShape {
    pub(crate) fn of<A: WorthAction, C: ActionCodec<A>>(conditional: bool) -> Option<Self> {
        C::JSON.map(|descriptor| (descriptor.0)(conditional))
    }

    pub(crate) fn accepts(fields: &[JsonField], value: &Json, input: bool) -> bool {
        let Some(object) = value.as_object() else {
            return false;
        };
        object
            .keys()
            .all(|key| fields.iter().any(|f| f.name == key))
            && fields.iter().all(|field| {
                let Some(v) = object.get(field.name) else {
                    return input && field.optional();
                };
                if v.is_null() {
                    return field.nullable;
                }
                match &field.kind {
                    FieldKind::Record(children) => Self::accepts(children, v, input),
                    FieldKind::Scalar(kind) => match kind {
                        Scalar::Bool => v.is_boolean(),
                        Scalar::Text | Scalar::Decimal | Scalar::Entity => v.is_string(),
                        Scalar::I32 => v.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
                        Scalar::U32 => v.as_u64().is_some_and(|n| u32::try_from(n).is_ok()),
                        Scalar::Signed | Scalar::Timestamp => v.is_i64(),
                        Scalar::Unsigned => v.is_u64(),
                    },
                }
            })
    }
}
