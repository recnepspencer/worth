/// Declares an entry-local binding for a domain value without implementing a
/// Query trait on that value.
///
/// Use `scalar: String, canonical,` for a derived canonical value, optionally
/// followed by `validate: domain_validator`. A sealed original-text document
/// instead uses `native_envelope: DomainEnvelope` and its pure domain readers.
/// The manual scalar arm takes an encoder and an `Option<Value>` decoder.
/// Domain validators return `Result<(), &'static str>`.
///
/// For a variable-length binary record column, implement
/// [`BinaryValueDelegate`](crate::facade::application_schema::BinaryValueDelegate)
/// for the column value's codec and declare `binary: Delegate`. The binding
/// uses `ScalarAspectType::InlineBytes`. Implement `Scalar<Value>` on the
/// record's binding set and use the binding set in `#[worth_query(bindings = ...)]`.
///
/// ```
/// use worth_query_declaration::facade::application_schema::{
///     fragment::Scalar, ApplicationReadableScalarValueBinding, ApplicationScalarValueBinding,
///     BinaryValueDelegate, BinaryValueWriter, ScalarAspectType, ValueCodecDenial, ValueDecodeAdmission,
/// };
/// use worth_query_declaration::{worth_query_native_scalar_bindings, worth_query_value_binding};
///
/// struct BytesCodec;
/// impl BinaryValueDelegate for BytesCodec {
///     type Value = Vec<u8>;
///     const MAXIMUM_WIRE_BYTES: usize = 1025;
///
///     fn encode(value: &Vec<u8>, output: &mut dyn BinaryValueWriter) -> Result<(), ValueCodecDenial> {
///         output.write(&[1])?;
///         output.write(value)
///     }
///
///     fn admit(raw: &[u8], admission: &mut ValueDecodeAdmission<'_>) -> Result<Vec<u8>, ValueCodecDenial> {
///         let [1, data @ ..] = raw else { return Err(ValueCodecDenial::Malformed) };
///         admission.admit(data.len(), data.len())?;
///         let mut value = Vec::new();
///         value.try_reserve_exact(data.len()).map_err(|_| ValueCodecDenial::Allocation)?;
///         value.extend_from_slice(data);
///         Ok(value)
///     }
/// }
/// worth_query_value_binding!(Bytes for Vec<u8> {
///     identity: "example.bytes.v1", binary: BytesCodec
/// });
/// worth_query_native_scalar_bindings!(Codecs);
/// impl Scalar<Vec<u8>> for Codecs {
///     type Binding = Bytes;
/// }
/// assert_eq!(Bytes::SCALAR_FAMILY, ScalarAspectType::InlineBytes);
/// for value in [vec![], vec![4, 7, 2]] {
///     assert_eq!(Bytes::decode(&Bytes::encode(&value).unwrap()).unwrap(), value);
/// }
/// ```
#[macro_export]
macro_rules! worth_query_value_binding {
    ($vis:vis $Binding:ident for $Value:ty {
        identity: $identity:literal, scalar: String, canonical: $bounds:expr
    }) => {
        $crate::worth_query_value_binding!($vis $Binding for $Value {
            identity: $identity, scalar: String, canonical: $bounds,
        });
    };
    ($vis:vis $Binding:ident for $Value:ty {
        identity: $identity:literal, binary: $Delegate:ty
        $(, unit: $unit:literal)? $(, frame: $frame:literal)?
        $(, validate: $validate:path)? $(,)?
    }) => {
        $crate::__worth_query_binary_value_binding!($vis $Binding for $Value {
            identity: $identity, binary: $Delegate,
            $(unit: $unit,)? $(frame: $frame,)? $(validate: $validate,)?
        });
    };
    ($vis:vis $Binding:ident for $Value:ty {
        identity: $identity:literal, scalar: String, canonical: $bounds:expr, domain_value,
        $(unit: $unit:literal,)? $(frame: $frame:literal,)?
        $(validate: $validate:path $(,)?)?
    }) => {
        $crate::worth_query_value_binding!(@canonical domain; $vis $Binding for $Value {
            identity: $identity, scalar: String, canonical: $bounds,
            $(unit: $unit,)? $(frame: $frame,)? $(validate: $validate,)?
        });
    };
    (
        $vis:vis $Binding:ident for $Value:ty {
            identity: $identity:literal, native_envelope: $Codec:ty $(,)?
        }
    ) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        $vis struct $Binding;
        impl $crate::facade::application_schema::ApplicationScalarValueBinding for $Binding {
            type Value = $Value;
            type Unit = ();
            type Decode = $crate::facade::application_schema::ApplicationValueDecodeAvailable;
            type Identity = $crate::facade::application_schema::ApplicationValueIsNotIdentity;
            type SignedAggregate = $crate::facade::application_schema::ApplicationValueSignedAggregateUnavailable;
            const IDENTITY_NAME: &'static str = $identity;
            const SCALAR_FAMILY: $crate::facade::application_schema::ScalarAspectType = $crate::facade::application_schema::ScalarAspectType::String;
            const SUPPORTS_ADMITTED_DECODE: bool = <$Codec as $crate::facade::application_schema::CanonicalValue>::SUPPORTS_ADMISSION;
            fn canonical_contract() -> Option<$crate::facade::application_schema::ApplicationCanonicalValueContract> {
                Some($crate::facade::application_schema::ApplicationCanonicalValueContract::document::<$Codec>())
            }
            fn validate(value: &Self::Value) -> Result<(), $crate::facade::application_schema::ApplicationValueValidationDenial> {
                // The domain owner seals the body/text pair; preserve its wire policy.
                if <$Codec as $crate::facade::application_schema::CanonicalDocumentCodec>::BOUNDS
                    .maximum_wire_bytes().is_some_and(|maximum|
                        <$Codec as $crate::facade::application_schema::CanonicalDocumentCodec>::encoded(value).len() > maximum)
                {
                    return Err($crate::facade::application_schema::ApplicationValueValidationDenial::rejected(
                        Self::IDENTITY, "native record exceeds its wire bound"));
                }
                Ok(())
            }
            fn encode(value: &Self::Value) -> Result<$crate::facade::application_schema::ApplicationValue, $crate::facade::application_schema::ApplicationValueEncodeDenial> {
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(value)?;
                $crate::facade::application_schema::encode_application_document::<$Codec>(value, Self::IDENTITY)
            }
        }
        impl $crate::facade::application_schema::ApplicationReadableScalarValueBinding for $Binding {
            fn decode(raw: &$crate::facade::application_schema::ApplicationValue) -> Result<Self::Value, $crate::facade::application_schema::ApplicationValueDecodeDenial> {
                $crate::facade::application_schema::decode_application_document::<$Codec>(raw, <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY, None)
            }
            fn decode_admitted(raw: &$crate::facade::application_schema::ApplicationValue, admission: &mut $crate::facade::application_schema::ValueDecodeAdmission<'_>) -> Result<Self::Value, $crate::facade::application_schema::ApplicationValueDecodeDenial> {
                $crate::facade::application_schema::decode_application_document::<$Codec>(raw, <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY, Some(admission))
            }
        }
    };
    (
        $vis:vis $Binding:ident for $Value:ty {
            identity: $identity:literal, scalar: String, canonical,
            $(unit: $unit:literal,)? $(frame: $frame:literal,)?
            $(validate: $validate:path $(,)?)?
        }
    ) => {
        $crate::worth_query_value_binding!($vis $Binding for $Value {
            identity: $identity, scalar: String,
            canonical: $crate::facade::application_schema::ValueDecodeBounds::unrestricted(),
            $(unit: $unit,)? $(frame: $frame,)?
            $(validate: $validate,)?
        });
    };
    (
        $vis:vis $Binding:ident for $Value:ty {
            identity: $identity:literal,
            scalar: String,
            canonical: $bounds:expr,
            $(unit: $unit:literal,)? $(frame: $frame:literal,)?
            $(validate: $validate:path $(,)?)?
        }
    ) => {
        $crate::worth_query_value_binding!(@canonical plain; $vis $Binding for $Value {
            identity: $identity, scalar: String, canonical: $bounds,
            $(unit: $unit,)? $(frame: $frame,)? $(validate: $validate,)?
        });
    };
    (@canonical $posture:ident; $vis:vis $Binding:ident for $Value:ty {
        identity: $identity:literal, scalar: String, canonical: $bounds:expr,
        $(unit: $unit:literal,)? $(frame: $frame:literal,)?
        $(validate: $validate:path $(,)?)?
    }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        $vis struct $Binding;
        impl $Binding {
            const CANONICAL_BOUNDS: $crate::facade::application_schema::ValueDecodeBounds = $bounds;
        }
        impl $crate::facade::application_schema::ApplicationScalarValueBinding for $Binding {
            type Value = $Value;
            type Unit = ();
            type Decode = $crate::facade::application_schema::ApplicationValueDecodeAvailable;
            type Identity = $crate::facade::application_schema::ApplicationValueIsNotIdentity;
            type SignedAggregate = $crate::facade::application_schema::ApplicationValueSignedAggregateUnavailable;
            const IDENTITY_NAME: &'static str = $identity;
            const DOMAIN_VALUE: bool = $crate::worth_query_value_binding!(@domain $posture);
            const UNIT: Option<$crate::facade::application_schema::ApplicationUnitIdentity> = $crate::worth_query_value_binding!(@unit $($unit)?);
            const FRAME: Option<$crate::facade::application_schema::ApplicationFrameIdentity> = $crate::worth_query_value_binding!(@frame $($frame)?);
            const SCALAR_FAMILY: $crate::facade::application_schema::ScalarAspectType = $crate::facade::application_schema::ScalarAspectType::String;
            const SUPPORTS_ADMITTED_DECODE: bool = <$Value as $crate::facade::application_schema::CanonicalValue>::SUPPORTS_ADMISSION;
            fn canonical_contract() -> Option<$crate::facade::application_schema::ApplicationCanonicalValueContract> {
                Some($crate::worth_query_value_binding!(@contract $posture; $Value; Self::CANONICAL_BOUNDS))
            }
            fn validate(value: &Self::Value) -> Result<(), $crate::facade::application_schema::ApplicationValueValidationDenial> {
                $crate::worth_query_value_binding!(@validate
                    <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY,
                    value $(, $validate)?)
            }
            fn encode(value: &Self::Value) -> Result<$crate::facade::application_schema::ApplicationValue, $crate::facade::application_schema::ApplicationValueEncodeDenial> {
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(value)?;
                $crate::facade::application_schema::encode_stored_canonical_value(value, Self::CANONICAL_BOUNDS)
                    .map(|text| $crate::facade::application_schema::ApplicationValue::String(text))
                    .map_err(|cause| $crate::facade::application_schema::ApplicationValueEncodeDenial::Canonical {
                        binding_identity: <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY,
                        cause,
                    })
            }
        }
        impl $crate::facade::application_schema::ApplicationReadableScalarValueBinding for $Binding {
            fn decode(raw: &$crate::facade::application_schema::ApplicationValue) -> Result<Self::Value, $crate::facade::application_schema::ApplicationValueDecodeDenial> {
                let value = $crate::facade::application_schema::decode_application_canonical_value::<Self::Value>(
                    raw, Self::CANONICAL_BOUNDS, <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY,
                )?;
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(&value)?;
                Ok(value)
            }
            fn decode_admitted(
                raw: &$crate::facade::application_schema::ApplicationValue,
                admission: &mut $crate::facade::application_schema::ValueDecodeAdmission<'_>,
            ) -> Result<Self::Value, $crate::facade::application_schema::ApplicationValueDecodeDenial> {
                let value = $crate::facade::application_schema::decode_application_canonical_value_with_admission::<Self::Value>(
                    raw, Self::CANONICAL_BOUNDS, <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY,
                    admission,
                )?;
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(&value)?;
                Ok(value)
            }
        }
    };
    (
        $vis:vis $Binding:ident for $Value:ty {
            identity: $identity:literal,
            scalar: $scalar:ident,
            $(unit: $unit:literal,)?
            $(frame: $frame:literal,)?
            $(validate: $validate:path,)?
            encode: $encode:path,
            decode: $decode:path $(,)?
        }
    ) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        $vis struct $Binding;

        impl $crate::facade::application_schema::ApplicationScalarValueBinding for $Binding {
            type Value = $Value;
            type Unit = ();
            type Decode = $crate::facade::application_schema::ApplicationValueDecodeAvailable;
            type Identity = $crate::facade::application_schema::ApplicationValueIsNotIdentity;
            type SignedAggregate = $crate::facade::application_schema::ApplicationValueSignedAggregateUnavailable;

            const IDENTITY_NAME: &'static str = $identity;
            const SCALAR_FAMILY: $crate::facade::application_schema::ScalarAspectType =
                $crate::facade::application_schema::ScalarAspectType::$scalar;
            const UNIT: Option<
                $crate::facade::application_schema::ApplicationUnitIdentity,
            > = $crate::worth_query_value_binding!(@unit $($unit)?);
            const FRAME: Option<
                $crate::facade::application_schema::ApplicationFrameIdentity,
            > = $crate::worth_query_value_binding!(@frame $($frame)?);

            fn validate(
                value: &Self::Value,
            ) -> Result<
                (),
                $crate::facade::application_schema::ApplicationValueValidationDenial,
            > {
                $crate::worth_query_value_binding!(
                    @validate <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY.clone(), value $(, $validate)?
                )
            }

            fn encode(
                value: &Self::Value,
            ) -> Result<
                $crate::facade::application_schema::ApplicationValue,
                $crate::facade::application_schema::ApplicationValueEncodeDenial,
            > {
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(value)?;
                Ok($crate::facade::application_schema::ApplicationValue::$scalar(
                    ($encode)(value),
                ))
            }

        }

        impl $crate::facade::application_schema::ApplicationReadableScalarValueBinding
            for $Binding
        {
            fn decode(
                value: &$crate::facade::application_schema::ApplicationValue,
            ) -> Result<
                Self::Value,
                $crate::facade::application_schema::ApplicationValueDecodeDenial,
            > {
                let observed = value.value_family();
                let $crate::facade::application_schema::ApplicationValue::$scalar(carrier) = value
                else {
                    return Err(
                        $crate::facade::application_schema::ApplicationValueDecodeDenial::ScalarFamilyMismatch {
                            binding_identity: <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY.clone(),
                            expected: <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::SCALAR_FAMILY,
                            observed,
                        },
                    );
                };
                let decoded = ($decode)(carrier.clone()).ok_or_else(|| {
                    $crate::facade::application_schema::ApplicationValueDecodeDenial::CodecRejected {
                        binding_identity: <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::IDENTITY.clone(),
                    }
                })?;
                <Self as $crate::facade::application_schema::ApplicationScalarValueBinding>::validate(&decoded)?;
                Ok(decoded)
            }
        }
    };
    (@domain domain) => { true };
    (@domain plain) => { false };
    (@contract domain; $Value:ty; $bounds:expr) => {
        $crate::facade::application_schema::ApplicationCanonicalValueContract::domain_of::<$Value>($bounds)
    };
    (@contract plain; $Value:ty; $bounds:expr) => {
        $crate::facade::application_schema::ApplicationCanonicalValueContract::of::<$Value>($bounds)
    };
    (@unit $unit:literal) => {
        Some($crate::facade::application_schema::ApplicationUnitIdentity::declared($unit))
    };
    (@unit) => { None };
    (@frame $frame:literal) => {
        Some($crate::facade::application_schema::ApplicationFrameIdentity::declared($frame))
    };
    (@frame) => { None };
    (@validate $identity:expr, $value:ident, $validate:path) => {
        ($validate)($value).map_err(|reason| {
            $crate::facade::application_schema::ApplicationValueValidationDenial::rejected(
                $identity,
                reason,
            )
        })
    };
    (@validate $identity:expr, $value:ident) => {{
        let _ = (&$identity, $value);
        Ok(())
    }};
}
