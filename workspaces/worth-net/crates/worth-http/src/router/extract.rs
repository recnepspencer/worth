use http::Uri;
use serde::de::DeserializeOwned;

use super::radix::{parameter_name, segments};
use crate::protocol::ProblemDetails;

/// Request values available to a typed extractor after authentication.
pub struct HttpInput<'a> {
    pub uri: &'a Uri,
    pub body: &'a [u8],
    pub(super) pattern: &'a str,
}

impl HttpInput<'_> {
    pub fn path_parameters(&self) -> impl Iterator<Item = (&str, &str)> {
        segments(self.pattern)
            .into_iter()
            .flatten()
            .zip(segments(self.uri.path()).into_iter().flatten())
            .filter_map(|(pattern, value)| Some((parameter_name(pattern)?, value)))
    }
}

pub trait HttpExtract<Intent>: Send + Sync + 'static {
    /// Whether this extractor consumes a bounded request body.
    const READS_BODY: bool;

    fn extract(&self, input: HttpInput<'_>) -> Result<Intent, ProblemDetails>;
}

pub struct JsonBodyExtractor;

impl<T: DeserializeOwned> HttpExtract<T> for JsonBodyExtractor {
    const READS_BODY: bool = true;

    fn extract(&self, input: HttpInput<'_>) -> Result<T, ProblemDetails> {
        serde_json::from_slice(input.body).map_err(|_| ProblemDetails::bad_request())
    }
}

/// Compose separately decoded path and JSON data into the action intent.
pub struct PathAndJsonExtractor<Combine, Path, Body> {
    combine: Combine,
    types: std::marker::PhantomData<fn(Path, Body)>,
}

impl<Combine, Path, Body> PathAndJsonExtractor<Combine, Path, Body> {
    pub fn new(combine: Combine) -> Self {
        Self {
            combine,
            types: std::marker::PhantomData,
        }
    }
}

impl<Action, Combine, Path, Body> HttpExtract<Action> for PathAndJsonExtractor<Combine, Path, Body>
where
    Path: DeserializeOwned + 'static,
    Body: DeserializeOwned + 'static,
    Combine: Fn(Path, Body) -> Action + Send + Sync + 'static,
{
    const READS_BODY: bool = true;

    fn extract(&self, input: HttpInput<'_>) -> Result<Action, ProblemDetails> {
        let path = decode_path(&input)?;
        let body = serde_json::from_slice(input.body).map_err(|_| ProblemDetails::bad_request())?;
        Ok((self.combine)(path, body))
    }
}

pub struct PathExtractor;

impl<T: DeserializeOwned> HttpExtract<T> for PathExtractor {
    const READS_BODY: bool = false;

    fn extract(&self, input: HttpInput<'_>) -> Result<T, ProblemDetails> {
        decode_path(&input)
    }
}

pub struct QueryExtractor;

impl<T: DeserializeOwned> HttpExtract<T> for QueryExtractor {
    const READS_BODY: bool = false;

    fn extract(&self, input: HttpInput<'_>) -> Result<T, ProblemDetails> {
        let query = input.uri.query().unwrap_or_default();
        validate_percent_encoding(query)?;
        serde_urlencoded::from_str(query).map_err(|_| ProblemDetails::bad_request())
    }
}

fn decode_path<T: DeserializeOwned>(input: &HttpInput<'_>) -> Result<T, ProblemDetails> {
    let mut encoded = form_urlencoded::Serializer::new(String::new());
    for (name, raw) in input.path_parameters() {
        validate_percent_encoding(raw)?;
        let value = percent_encoding::percent_decode_str(raw)
            .decode_utf8()
            .map_err(|_| ProblemDetails::bad_request())?;
        encoded.append_pair(name, &value);
    }
    serde_urlencoded::from_str(&encoded.finish()).map_err(|_| ProblemDetails::bad_request())
}

fn validate_percent_encoding(value: &str) -> Result<(), ProblemDetails> {
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%'
            && !bytes
                .by_ref()
                .take(2)
                .map(|byte| byte.is_ascii_hexdigit())
                .eq([true, true])
        {
            return Err(ProblemDetails::bad_request());
        }
    }
    Ok(())
}
