use std::time::Duration;

/// The disposition of governed changes waiting for a slow peer.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BackpressurePolicy {
    /// Keep the newest complete state, replacing superseded deliveries.
    CoalesceLatest { max_buffered_frames: usize },
    /// End the stream when the delivery window is exhausted.
    DisconnectOnLag { max_buffered_frames: usize },
}

impl BackpressurePolicy {
    pub(super) fn capacity(self) -> usize {
        match self {
            Self::CoalesceLatest {
                max_buffered_frames,
            }
            | Self::DisconnectOnLag {
                max_buffered_frames,
            } => max_buffered_frames,
        }
    }
}

/// Per-connection delivery and lifetime limits for HTTP streaming routes.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub struct LiveStreamPolicy {
    pub backpressure: BackpressurePolicy,
    pub heartbeat_interval: Duration,
    pub max_connection_lifetime: Option<Duration>,
}

impl LiveStreamPolicy {
    pub(crate) fn is_valid(self) -> bool {
        (1..=1024).contains(&self.backpressure.capacity())
            && !self.heartbeat_interval.is_zero()
            && self.heartbeat_interval <= Duration::from_secs(86_400)
            && self.max_connection_lifetime.is_none_or(|lifetime| {
                !lifetime.is_zero() && tokio::time::Instant::now().checked_add(lifetime).is_some()
            })
    }
}

/// Application message protocol negotiated in the WebSocket handshake.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum WebSocketSubprotocol {
    WorthReactiveV1,
}

impl WebSocketSubprotocol {
    pub(super) const fn token(self) -> &'static str {
        match self {
            Self::WorthReactiveV1 => "worth.reactive.v1",
        }
    }
}
