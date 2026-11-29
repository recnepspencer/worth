//! Identical String wire meaning with a scoped decoder refusal in the court.
use super::super::*;
use std::cell::Cell;
use worth_foundational::facade::{AspectValue, ScalarAspectType};

thread_local! { static REFUSE: Cell<bool> = const { Cell::new(false) }; }

pub fn refuse_during<T>(read: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            REFUSE.set(false);
        }
    }
    assert!(!REFUSE.replace(true));
    let _reset = Reset;
    read()
}

pub struct DecodeProbeKey;

impl ApplicationScalarValueBinding for DecodeProbeKey {
    type Value = String;
    type Unit = ();
    type Decode = <StringApplicationValueBinding as ApplicationScalarValueBinding>::Decode;
    type Identity = <StringApplicationValueBinding as ApplicationScalarValueBinding>::Identity;
    type SignedAggregate = ApplicationValueSignedAggregateUnavailable;

    const IDENTITY_NAME: &'static str = "content-door.decode-probe-key.v1";
    const SCALAR_FAMILY: ScalarAspectType = ScalarAspectType::String;
    const SUPPORTS_ADMITTED_DECODE: bool = true;
    const NATIVE_INPUT_ADMISSION: Option<ApplicationNativeInputDecodeProfile> =
        StringApplicationValueBinding::NATIVE_INPUT_ADMISSION;

    fn validate(value: &String) -> Result<(), ApplicationValueValidationDenial> {
        StringApplicationValueBinding::validate(value)
    }

    fn encode(value: &String) -> Result<AspectValue, ApplicationValueEncodeDenial> {
        StringApplicationValueBinding::encode(value)
    }
}

impl ApplicationReadableScalarValueBinding for DecodeProbeKey {
    fn decode(value: &AspectValue) -> Result<String, ApplicationValueDecodeDenial> {
        if REFUSE.get() {
            return Err(ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: Self::IDENTITY,
            });
        }
        StringApplicationValueBinding::decode(value)
    }

    fn decode_admitted(
        value: &AspectValue,
        admission: &mut ValueDecodeAdmission<'_>,
    ) -> Result<String, ApplicationValueDecodeDenial> {
        let decoded = StringApplicationValueBinding::decode_admitted(value, admission)?;
        if REFUSE.get() {
            return Err(ApplicationValueDecodeDenial::CodecRejected {
                binding_identity: Self::IDENTITY,
            });
        }
        Ok(decoded)
    }
}

impl ApplicationIdentityScalarValueBinding for DecodeProbeKey {}
