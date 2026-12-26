//! A webhook delivery as it crosses the ingress boundary: its event id,
//! send time and signatures are parsed here, once, into validated values,
//! and every later check reads those values, never the raw headers. The
//! signed content is the event id, the send time in whole seconds and the
//! exact body bytes, each separated by one `.`: an event id never holds a
//! `.` and a send time only digits, so no two deliveries share content.
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use bytes::Bytes;
use http::{HeaderMap, Response, StatusCode};
use worth_query_host::Timestamp;

use crate::Error;

/// The largest body any provider may admit.
pub const MAX_WEBHOOK_BODY: usize = 1 << 20;
/// A provider's body limit unless its configuration says otherwise.
pub const DEFAULT_MAX_BODY: usize = 256 * 1024;
/// How far a delivery's send time may be from the home clock, either way,
/// unless its configuration says otherwise.
pub const DEFAULT_REPLAY_WINDOW: Duration = Duration::from_secs(300);

const MAX_PROVIDER: usize = 64;
const MAX_EVENT_ID: usize = 128;
const MAX_SECONDS_DIGITS: usize = 11;
const MAX_SIGNATURES: usize = 4;
const MAX_SIGNATURE_BYTES: usize = 4096;
const MICROS: i64 = 1_000_000;

/// The headers one signing scheme reads.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WebhookHeaders {
    pub event_id: &'static str,
    pub timestamp: &'static str,
    pub signature: &'static str,
}

impl WebhookHeaders {
    /// Worth-to-Worth: `X-Worth-Signature: v1,kid=<kid>,sig=<base64>`.
    pub const WORTH: Self = Self {
        event_id: "x-worth-event-id",
        timestamp: "x-worth-timestamp",
        signature: "x-worth-signature",
    };
    /// Standard Webhooks: `webhook-signature: v1,<base64>` (HMAC) or
    /// `v1a,<base64>` (Ed25519), space-separated.
    pub const STANDARD: Self = Self {
        event_id: "webhook-id",
        timestamp: "webhook-timestamp",
        signature: "webhook-signature",
    };
}

/// A provider's name: 1 to 64 bytes of `a-z`, `0-9`, `-` and `_`. It
/// names the provider's route, `/webhooks/<provider>`.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProviderId(&'static str);

impl ProviderId {
    pub fn new(name: &'static str) -> Result<Self, Error> {
        let valid =
            |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
        match (1..=MAX_PROVIDER).contains(&name.len()) && name.bytes().all(|b| valid(&b)) {
            true => Ok(Self(name)),
            false => Err(Error::InvalidConfig),
        }
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// A provider's id for one event: 1 to 128 bytes of ASCII letters, digits,
/// `-`, `_` and `:`.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct EventId(Box<str>);

impl EventId {
    pub fn parse(text: &str) -> Result<Self, Error> {
        let valid = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':');
        match (1..=MAX_EVENT_ID).contains(&text.len()) && text.bytes().all(valid) {
            true => Ok(Self(text.into())),
            false => Err(Error::WebhookRefused),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which signing scheme one signature claims.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SignatureVersion {
    /// `v1`: HMAC, or the ML-DSA-65 + Ed25519 hybrid with a `kid`.
    V1,
    /// `v1a`: Ed25519.
    V1a,
}

/// One signature of a delivery, decoded.
#[derive(Clone, Debug)]
pub struct Signature {
    version: SignatureVersion,
    kid: Option<Box<str>>,
    bytes: Vec<u8>,
}

impl Signature {
    pub fn version(&self) -> SignatureVersion {
        self.version
    }

    /// The key the signer names, for schemes that name one.
    pub fn kid(&self) -> Option<&str> {
        self.kid.as_deref()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// One space-separated entry: a version, then either one bare base64
    /// signature or `kid=` and `sig=` fields. `None` for an unknown version.
    fn parse(entry: &str) -> Result<Option<Self>, Error> {
        let mut fields = entry.split(',');
        let version = match fields.next() {
            Some("v1") => SignatureVersion::V1,
            Some("v1a") => SignatureVersion::V1a,
            _ => return Ok(None),
        };
        let (mut kid, mut sig) = (None, None);
        for field in fields {
            if let Some(value) = field.strip_prefix("kid=") {
                kid = Some(value.into());
            } else {
                let value = field.strip_prefix("sig=").unwrap_or(field);
                if sig.replace(decode(value)?).is_some() {
                    return Err(Error::WebhookRefused);
                }
            }
        }
        let bytes = sig.ok_or(Error::WebhookRefused)?;
        Ok(Some(Self {
            version,
            kid,
            bytes,
        }))
    }
}

fn decode(value: &str) -> Result<Vec<u8>, Error> {
    let bytes = STANDARD.decode(value).map_err(|_| Error::WebhookRefused)?;
    match (1..=MAX_SIGNATURE_BYTES).contains(&bytes.len()) {
        true => Ok(bytes),
        false => Err(Error::WebhookRefused),
    }
}

/// Every signature one delivery carries, at most four.
#[derive(Clone, Debug)]
pub struct Signatures(Vec<Signature>);

impl Signatures {
    fn parse(header: &str) -> Result<Self, Error> {
        let entries: Vec<&str> = header.split_ascii_whitespace().collect();
        if entries.is_empty() || entries.len() > MAX_SIGNATURES {
            return Err(Error::WebhookRefused);
        }
        let mut parsed = Vec::with_capacity(entries.len());
        for entry in entries {
            parsed.extend(Signature::parse(entry)?);
        }
        Ok(Self(parsed))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Signature> {
        self.0.iter()
    }
}

/// A delivery's headers, parsed and bounded, with its exact body.
pub(crate) struct Delivery<'a> {
    pub event: Option<EventId>,
    pub sent_at: Timestamp,
    seconds: u64,
    pub signatures: Signatures,
    pub body: &'a [u8],
}

impl<'a> Delivery<'a> {
    /// The delivery `headers` and `body` carry under `names`. The event id
    /// header may be absent; a malformed one, a missing or malformed send
    /// time and a missing or malformed signature are refused alike.
    pub fn parse(
        headers: &HeaderMap,
        names: WebhookHeaders,
        body: &'a [u8],
    ) -> Result<Self, Error> {
        let text = |name: &str| -> Result<Option<&str>, Error> {
            match headers.get_all(name).iter().collect::<Vec<_>>().as_slice() {
                [] => Ok(None),
                [one] => one.to_str().map(Some).map_err(|_| Error::WebhookRefused),
                _ => Err(Error::WebhookRefused),
            }
        };
        let event = text(names.event_id)?.map(EventId::parse).transpose()?;
        let stamp = text(names.timestamp)?.ok_or(Error::WebhookRefused)?;
        let (seconds, sent_at) = seconds(stamp)?;
        let signature = text(names.signature)?.ok_or(Error::WebhookRefused)?;
        Ok(Self {
            event,
            sent_at,
            seconds,
            signatures: Signatures::parse(signature)?,
            body,
        })
    }

    /// The bytes every signature of the delivery signs.
    pub fn content(&self) -> Vec<u8> {
        let id = self.event.as_ref().map_or("", EventId::as_str);
        signed_content(id, self.seconds, self.body)
    }
}

/// Whole seconds since the Unix epoch, as at most eleven ASCII digits.
fn seconds(text: &str) -> Result<(u64, Timestamp), Error> {
    let digits =
        (1..=MAX_SECONDS_DIGITS).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit());
    let seconds: u64 = match digits {
        true => text.parse().map_err(|_| Error::WebhookRefused)?,
        false => return Err(Error::WebhookRefused),
    };
    let micros = i64::try_from(seconds)
        .ok()
        .and_then(|s| s.checked_mul(MICROS))
        .ok_or(Error::WebhookRefused)?;
    Ok((seconds, Timestamp::from_unix_micros(micros)))
}

/// The whole seconds of `at`, as a sender puts them in its timestamp.
pub(crate) fn whole_seconds(at: Timestamp) -> u64 {
    u64::try_from(at.unix_micros().div_euclid(MICROS)).unwrap_or(0)
}

/// The content a signer signs: `<id>.<seconds>.<body>`.
pub(crate) fn signed_content(id: &str, seconds: u64, body: &[u8]) -> Vec<u8> {
    let head = format!("{id}.{seconds}.");
    [head.as_bytes(), body].concat()
}

/// Whether `sent_at` lies within `window` of `now`, before or after.
pub(crate) fn within(window: Duration, sent_at: Timestamp, now: Timestamp) -> bool {
    let late = sent_at.checked_add_whole_micros(window);
    let early = now.checked_add_whole_micros(window);
    matches!((late, early), (Ok(late), Ok(early)) if now <= late && sent_at <= early)
}

pub(crate) fn encode_signature(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// The answer to one delivery: `200 OK` for a delivery appended or already
/// held, and a status naming why any other was refused.
pub(crate) fn reply<T>(received: Result<T, Error>) -> Response<Bytes> {
    let status = match received {
        Ok(_) => StatusCode::OK,
        Err(Error::WebhookRefused) => StatusCode::UNAUTHORIZED,
        Err(Error::DeliveryOutsideWindow) => StatusCode::BAD_REQUEST,
        Err(Error::BodyTooLarge) => StatusCode::PAYLOAD_TOO_LARGE,
        Err(
            Error::Home(_)
            | Error::Signing(_)
            | Error::Codec(_)
            | Error::LeaseRefused
            | Error::LeaseExpired
            | Error::StaleAttempt
            | Error::JobEnded
            | Error::RefusedAuthority
            | Error::StagingFull
            | Error::StagingOverPrivileged
            | Error::QuorumRequired
            | Error::UnknownIntake
            | Error::JobExists
            | Error::UnknownJob
            | Error::UnknownWebhook
            | Error::IngressOverPrivileged
            | Error::InvalidProgress
            | Error::InvalidConfig
            | Error::ManifestRefused
            | Error::PluginOverPrivileged
            | Error::PluginConflict
            | Error::PluginInactive
            | Error::UnknownPlugin
            | Error::UndeclaredRoute,
        ) => StatusCode::SERVICE_UNAVAILABLE,
    };
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}
