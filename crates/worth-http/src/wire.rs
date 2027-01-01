use crate::{binary::bounded, Error};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as BASE, Engine as _};
use bytes::Bytes;
use serde_json::Value;
use worth_id::Domain;
use worth_query_decl::lowering::Derivation;

pub type WorthFrame = crate::BinaryFrame<Value>;
pub type WorthBin = crate::BinaryCodec<Value>;

/// A JSON request body or text frame. Malformed input is the caller's error.
pub(crate) fn json<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, Error> {
    serde_json::from_slice(bytes).map_err(|_| Error::Invalid)
}

pub(crate) fn canonical(value: &Value) -> Result<Vec<u8>, Error> {
    rmp_serde::to_vec(value).map_err(|_| Error::Encoding)
}

/// A REST page includes its continuation. A stream carries only the disclosed rows.
pub(crate) struct Validator(Derivation);

impl Validator {
    pub(crate) fn new<P: worth_query_decl::lowering::ProgramScope>(
        session: &worth_query_host::Session<P>,
        query: &str,
    ) -> Self {
        let purpose = session.purpose().map(|p| p.get().to_le_bytes());
        Self(
            Derivation::new(Domain::HttpRepresentation)
                .framed(&session.principal().to_le_bytes())
                .framed(purpose.as_slice().as_flattened())
                .framed(query.as_bytes()),
        )
    }

    pub(crate) fn cursor(&self, rows: &Value, next: Option<&str>) -> Result<String, Error> {
        Ok(BASE.encode(
            self.0
                .clone()
                .framed(&canonical(rows)?)
                .framed(&canonical(&Value::from(next))?)
                .finish(),
        ))
    }
}

pub(crate) fn frame(op: u8, data: &[u8]) -> Bytes {
    let mut bytes = Vec::with_capacity(data.len() + 10);
    bytes.push(0x80 | op);
    match data.len() {
        0..=125 => bytes.push(u8::try_from(data.len()).unwrap_or(125)),
        126..=65535 => {
            bytes.push(126);
            bytes.extend_from_slice(&u16::try_from(data.len()).unwrap_or(u16::MAX).to_be_bytes());
        }
        _ => {
            bytes.push(127);
            bytes.extend_from_slice(&u64::try_from(data.len()).unwrap_or(u64::MAX).to_be_bytes());
        }
    }
    bytes.extend_from_slice(data);
    bytes.into()
}

#[derive(Clone)]
pub(crate) struct Encoded {
    pub binary: Bytes,
    pub text: Bytes,
    pub sse: Bytes,
}

impl Encoded {
    pub fn new(frame: &WorthFrame) -> Result<Self, Error> {
        let binary = WorthBin::encode(frame)?;
        let text = bounded(serde_json::to_vec(frame).map_err(|_| Error::Encoding)?)?;
        let sse = Bytes::from([b"data: ".as_slice(), &text, b"\n\n"].concat());
        Ok(Self {
            binary: self::frame(2, &binary),
            text: self::frame(1, &text),
            sse,
        })
    }
}
