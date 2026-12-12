use super::{ActionCodec, Json, Scalar, WorthAction};
use crate::Error;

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
///
/// A hand-written list cannot describe an unrelated serde type.
/// ~~~compile_fail
/// use worth_http::{JsonObject, JsonRecord, json_record};
/// json_record! { struct Old { name: String } }
/// #[derive(serde::Serialize, serde::Deserialize)]
/// struct New { name: String, count: u32 }
/// impl JsonRecord for New {
///     fn record() -> JsonObject<Self> { Old::record() }
/// }
/// ~~~
///
/// ~~~
/// use worth_http::json_record;
/// json_record! {
///     /// Human readable label
///     #[derive(Debug, Clone)]
///     pub struct Label {
///         /// Visible text
///         #[serde(rename = "display", default)]
///         pub text: String,
///     }
/// }
/// let label: Label = serde_json::from_str("{}")?;
/// assert_eq!(serde_json::to_string(&label.clone())?, r#"{"display":""}"#);
/// # Ok::<(), serde_json::Error>(())
/// ~~~
#[macro_export]
macro_rules! json_record {
    ($(#[$outer:ident $(= $text:literal)? $(($($derive:path),* $(,)?))?])*
     $vis:vis struct $name:ident {
        $($(#[$attr:ident $(= $doc:literal)? $(($($opt:ident $(= $arg:literal)?),* $(,)?))?])*
          $fv:vis $key:ident: $ty:ty),* $(,)?
    }) => {
        $( $crate::json_record!(@struct $outer); )*
        $(#[$outer $(= $text)? $(($($derive),*))?])*
        #[derive(::serde::Serialize, ::serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        $vis struct $name {
            $($(#[$attr $(= $doc)? $(($($opt $(= $arg)?),*))?])* $fv $key: $ty,)*
        }
        impl $crate::JsonRecord for $name {
            fn record() -> $crate::JsonObject<Self> {
                $(
                    let $key = <$ty as $crate::JsonValue>::field(stringify!($key));
                    $(
                        $crate::json_record!(@field $attr);
                        $($(let $key = $crate::json_record!(@attr $key $opt $(= $arg)?);)*)?
                    )*
                )*
                $crate::json_record!(@object $($key),*).map(
                    |$crate::json_record!(@tuple $($key),*)| Self { $($key),* },
                    |Self { $($key),* }| $crate::json_record!(@tuple $($key),*),
                )
            }
        }
        impl $crate::JsonValue for $name {
            fn field(name: &'static str) -> $crate::JsonMember<Self> {
                <Self as $crate::JsonRecord>::record().nested(name)
            }
        }
    };
    (@struct doc) => {};
    (@struct derive) => {};
    (@field doc) => {};
    (@field serde) => {};
    (@attr $f:ident rename = $key:literal) => { $f.renamed($key) };
    (@attr $f:ident default) => { $f.defaulted() };
    (@object) => { $crate::JsonObject::empty() };
    (@object $k:ident $(,$rest:ident)*) => {
        $crate::JsonObject::cons($k, $crate::json_record!(@object $($rest),*))
    };
    (@tuple) => { () };
    (@tuple $k:ident $(,$rest:ident)*) => { ($k, $crate::json_record!(@tuple $($rest),*)) };
}

#[doc(hidden)]
// v2-guard: law-trait
pub trait JsonRecord: Sized + 'static {
    fn record() -> JsonObject<Self>;
}

#[doc(hidden)]
// v2-guard: law-trait
pub trait JsonValue: Sized + 'static {
    fn field(name: &'static str) -> JsonMember<Self>;
}

#[derive(Debug, serde::Serialize)]
pub(crate) enum FieldKind {
    Scalar(Scalar),
    Record(Vec<JsonField>),
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct JsonField {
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

type Decode<T> = Box<dyn Fn(Option<Json>) -> Result<T, Error> + Send + Sync>;
type Encode<T> = Box<dyn Fn(T) -> Result<Json, Error> + Send + Sync>;
type Object = serde_json::Map<String, Json>;

// A member's type and both directions of its conversion travel together.
// Only this module can supply the scalar codecs or name their wire kinds.
#[doc(hidden)]
pub struct JsonMember<T> {
    field: JsonField,
    decode: Decode<T>,
    encode: Encode<T>,
}

impl<T: 'static> JsonMember<T> {
    pub fn renamed(mut self, key: &'static str) -> Self {
        self.field.name = key;
        self
    }

    pub fn defaulted(mut self) -> Self
    where
        T: Default,
    {
        self.field.default = true;
        let decode = self.decode;
        self.decode = Box::new(move |value| match value {
            None => Ok(T::default()),
            Some(v) => decode(Some(v)),
        });
        self
    }
}

macro_rules! scalar {
    ($ty:ty, $kind:ident) => {
        impl JsonValue for $ty {
            fn field(name: &'static str) -> JsonMember<Self> {
                JsonMember {
                    field: JsonField::new(name, FieldKind::Scalar(Scalar::$kind)),
                    decode: Box::new(|v| {
                        serde_json::from_value(v.ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)
                    }),
                    encode: Box::new(|v| Ok(Json::from(v))),
                }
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
    fn field(name: &'static str) -> JsonMember<Self> {
        let JsonMember {
            mut field,
            decode,
            encode,
        } = T::field(name);
        field.nullable = true;
        JsonMember {
            field,
            decode: Box::new(move |v| match v {
                None | Some(Json::Null) => Ok(None),
                Some(value) => decode(Some(value)).map(Some),
            }),
            encode: Box::new(move |v| v.map_or(Ok(Json::Null), &encode)),
        }
    }
}

type Read<T> = Box<dyn Fn(&mut Object) -> Result<T, Error> + Send + Sync>;
type Write<T> = Box<dyn Fn(T, &mut Object) -> Result<(), Error> + Send + Sync>;

/// Each field extends the typed product consumed by the record constructor.
/// There is no API to attach a field list to an independent serde decoder.
#[doc(hidden)]
pub struct JsonObject<T> {
    fields: Vec<JsonField>,
    read: Read<T>,
    write: Write<T>,
}

impl JsonObject<()> {
    pub fn empty() -> Self {
        Self {
            fields: Vec::new(),
            read: Box::new(|_| Ok(())),
            write: Box::new(|(), _| Ok(())),
        }
    }
}

impl<T: 'static> JsonObject<T> {
    pub fn cons<H: 'static>(head: JsonMember<H>, tail: Self) -> JsonObject<(H, T)> {
        let JsonMember {
            field,
            decode,
            encode,
        } = head;
        let name = field.name;
        let Self {
            mut fields,
            read,
            write,
        } = tail;
        fields.insert(0, field);
        JsonObject {
            fields,
            read: Box::new(move |data| Ok((decode(data.remove(name))?, read(data)?))),
            write: Box::new(move |(h, t), data| {
                data.insert(name.to_owned(), encode(h)?);
                write(t, data)
            }),
        }
    }

    pub fn map<R: 'static>(self, build: fn(T) -> R, split: fn(R) -> T) -> JsonObject<R> {
        JsonObject {
            fields: self.fields,
            read: Box::new(move |data| (self.read)(data).map(build)),
            write: Box::new(move |v, data| (self.write)(split(v), data)),
        }
    }

    pub fn nested(self, name: &'static str) -> JsonMember<T> {
        let (fields, decode, encode) = self.parts();
        JsonMember {
            field: JsonField::new(name, FieldKind::Record(fields)),
            decode,
            encode,
        }
    }

    fn parts(self) -> (Vec<JsonField>, Decode<T>, Encode<T>) {
        let Self {
            fields,
            read,
            write,
        } = self;
        (
            fields,
            Box::new(move |v| {
                let Some(Json::Object(mut data)) = v else {
                    return Err(Error::Invalid);
                };
                let value = read(&mut data)?;
                if !data.is_empty() {
                    return Err(Error::Invalid);
                }
                Ok(value)
            }),
            Box::new(move |value| {
                let mut data = Object::new();
                write(value, &mut data)?;
                Ok(Json::Object(data))
            }),
        )
    }
}

pub struct JsonAction<A: WorthAction, C: ActionCodec<A> + ?Sized> {
    input: fn() -> JsonObject<C::Input>,
    output: fn() -> JsonObject<C::Output>,
}

impl<A: WorthAction, C: ActionCodec<A>> JsonAction<A, C>
where
    C::Input: JsonRecord,
    C::Output: JsonRecord,
{
    pub const fn of() -> Self {
        Self {
            input: C::Input::record,
            output: C::Output::record,
        }
    }
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct ActionShape {
    pub(crate) input: Vec<JsonField>,
    pub(crate) output: Vec<JsonField>,
    pub(crate) conditional: bool,
}

pub(crate) struct ActionWire<I, O> {
    pub(crate) shape: Option<ActionShape>,
    pub(crate) decode: Decode<I>,
    pub(crate) encode: Encode<O>,
}

impl<A: WorthAction, C: ActionCodec<A>> JsonAction<A, C> {
    pub(crate) fn mount(conditional: bool) -> ActionWire<C::Input, C::Output> {
        let Some(codec) = C::JSON else {
            return ActionWire {
                shape: None,
                decode: Box::new(|v| {
                    serde_json::from_value(v.ok_or(Error::Invalid)?).map_err(|_| Error::Invalid)
                }),
                encode: Box::new(|v| serde_json::to_value(v).map_err(|_| Error::Encoding)),
            };
        };
        let (input_fields, decode, _) = (codec.input)().parts();
        let (output_fields, _, encode) = (codec.output)().parts();
        ActionWire {
            shape: Some(ActionShape {
                input: input_fields,
                output: output_fields,
                conditional,
            }),
            decode,
            encode,
        }
    }
}
