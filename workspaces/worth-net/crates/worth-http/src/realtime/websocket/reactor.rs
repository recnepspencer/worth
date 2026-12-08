use std::{collections::BTreeMap, sync::Arc};

use bytes::Bytes;
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use worth_query_host::InstallableProgram;

use super::{
    frame::{self, FrameReader, Message, ReadError},
    SocketSources,
};
use crate::{
    protocol::{HttpDisclosurePosture, ProblemDetails},
    realtime::{
        controller::{LiveSource, LiveStreamController, StreamSignal, StreamStop},
        source::StreamEnd,
        LiveStreamPolicy, StreamContext,
    },
    server::Phase,
};

const MAX_SUBSCRIPTIONS: usize = 16;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Subscribe {
        id: u32,
        source: String,
        input: Value,
    },
    Unsubscribe {
        id: u32,
    },
}

pub(super) struct Socket<P: InstallableProgram> {
    subscriptions: BTreeMap<u32, LiveSource<P>>,
    controller: LiveStreamController,
    sources: Arc<SocketSources<P>>,
    policy: LiveStreamPolicy,
    disclosure: HttpDisclosurePosture,
    pub(super) context: Arc<StreamContext<P::Schema, P>>,
}

enum Closed {
    Code(u16),
    Peer(Bytes),
    Transport,
}

impl From<StreamEnd> for Closed {
    fn from(end: StreamEnd) -> Self {
        Self::Code(match end {
            StreamEnd::Revoked => 4003,
            StreamEnd::Lagged => 4008,
            StreamEnd::Failed => 1011,
        })
    }
}

impl<P> Socket<P>
where
    P: InstallableProgram + 'static,
    P::Schema: 'static,
{
    pub(super) fn open(
        context: StreamContext<P::Schema, P>,
        policy: LiveStreamPolicy,
        sources: Arc<SocketSources<P>>,
        disclosure: HttpDisclosurePosture,
    ) -> Result<Self, ProblemDetails> {
        let controller = LiveStreamController::open(&context, policy)?;
        Ok(Self {
            subscriptions: BTreeMap::new(),
            controller,
            sources,
            policy,
            disclosure,
            context: Arc::new(context),
        })
    }

    pub(super) async fn run<I>(mut self, io: I)
    where
        I: AsyncRead + AsyncWrite + Unpin,
    {
        let (input, mut output) = tokio::io::split(io);
        let mut reader = FrameReader::new(input, self.context.message_bytes);
        let end = self.serve(&mut reader, &mut output).await;
        self.subscriptions.clear();
        let close = match end {
            Closed::Code(code) => Bytes::copy_from_slice(&code.to_be_bytes()),
            Closed::Peer(payload) => payload,
            Closed::Transport => return,
        };
        if self.send(&mut output, frame::CLOSE, &close).await.is_ok() {
            let mut phase = self.context.phase();
            tokio::select! {
                biased;
                _ = phase.wait_for(|phase| *phase == Phase::Forced) => {}
                _ = tokio::time::timeout(self.context.timeout, output.shutdown()) => {}
            }
        }
    }

    async fn serve<R, W>(&mut self, reader: &mut FrameReader<R>, writer: &mut W) -> Closed
    where
        R: AsyncRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        loop {
            if *self.controller.phase.borrow() != Phase::Serving {
                return Closed::Code(1001);
            }
            let result = tokio::select! {
                frame = reader.next() => self.message(writer, frame).await,
                signal = self.controller.next() => match signal {
                    StreamSignal::Refresh => self.refresh_all(writer).await,
                    StreamSignal::Heartbeat => self.send(writer, frame::PING, b"").await,
                    StreamSignal::Stop(stop) => return stop.into(),
                },
            };
            if let Err(closed) = result {
                return closed;
            }
        }
    }

    async fn message<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        message: Result<Message, ReadError>,
    ) -> Result<(), Closed> {
        match message {
            Ok(Message::Text(bytes)) => match serde_json::from_slice(&bytes) {
                Ok(command) => self.command(writer, command).await,
                Err(_) => Err(Closed::Code(1007)),
            },
            Ok(Message::Close(payload)) => Err(Closed::Peer(payload)),
            Ok(Message::Ping(payload)) => self.send(writer, frame::PONG, &payload).await,
            Ok(Message::Pong) => Ok(()),
            Ok(Message::Binary) => Err(Closed::Code(1003)),
            Err(ReadError::Protocol) => Err(Closed::Code(1002)),
            Err(ReadError::TooLarge) => Err(Closed::Code(1009)),
            Err(ReadError::InvalidText) => Err(Closed::Code(1007)),
            Err(ReadError::Io) => Err(Closed::Transport),
        }
    }

    async fn command<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        command: Command,
    ) -> Result<(), Closed> {
        let (id, factory, input) = match command {
            Command::Unsubscribe { id } => {
                self.subscriptions.remove(&id);
                let done = format!("{{\"type\":\"unsubscribed\",\"id\":{id}}}");
                return self.send(writer, frame::TEXT, done.as_bytes()).await;
            }
            Command::Subscribe { id, source, input } => {
                (id, self.sources.get(&source).cloned(), input)
            }
        };
        if self.subscriptions.contains_key(&id) || self.subscriptions.len() == MAX_SUBSCRIPTIONS {
            return self.refused(writer, id, Status::Capacity).await;
        }
        let Some(factory) = factory else {
            return self.refused(writer, id, Status::Unavailable).await;
        };
        let context = self.context.clone();
        let policy = self.policy;
        let wake = self.controller.wake.clone();
        let disclosure = self.disclosure;
        let worker = context.worker.clone();
        let open = worker.run(move || {
            let source = factory.open(&context, input, policy, &wake, disclosure)?;
            Ok::<_, ProblemDetails>(LiveSource {
                source: Some(source),
                context,
            })
        });
        let open = tokio::select! {
            biased;
            stopped = self.controller.stopped() => return Err(stopped.into()),
            result = open => result.map_err(|_| Closed::Code(1011))?,
        };
        match open {
            Ok(source) => {
                self.subscriptions.insert(id, source);
                self.refresh(writer, id).await
            }
            Err(_) => self.refused(writer, id, Status::Unavailable).await,
        }
    }

    async fn refresh_all<W: AsyncWrite + Unpin>(&mut self, writer: &mut W) -> Result<(), Closed> {
        let ids: Vec<_> = self.subscriptions.keys().copied().collect();
        for id in ids {
            self.refresh(writer, id).await?;
        }
        Ok(())
    }

    async fn refresh<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        id: u32,
    ) -> Result<(), Closed> {
        let source = self
            .subscriptions
            .remove(&id)
            .expect("registered subscription");
        let (source, update) = tokio::select! {
            biased;
            stopped = self.controller.stopped() => return Err(stopped.into()),
            result = source.refresh() => result?,
        };
        self.subscriptions.insert(id, source);
        if let Some(update) = update {
            let mut message = format!("{{\"type\":\"snapshot\",\"id\":{id},\"data\":").into_bytes();
            message.extend_from_slice(&update);
            message.push(b'}');
            self.send(writer, frame::TEXT, &message).await?;
        }
        Ok(())
    }

    async fn refused<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        id: u32,
        status: Status,
    ) -> Result<(), Closed> {
        let reason = match status {
            Status::Capacity => "capacity",
            Status::Unavailable => "unavailable",
        };
        let message = format!("{{\"type\":\"refused\",\"id\":{id},\"reason\":\"{reason}\"}}");
        self.send(writer, frame::TEXT, message.as_bytes()).await
    }

    async fn send<W: AsyncWrite + Unpin>(
        &mut self,
        writer: &mut W,
        opcode: u8,
        bytes: &[u8],
    ) -> Result<(), Closed> {
        let mut phase = self.context.phase();
        tokio::select! {
            biased;
            _ = phase.wait_for(|phase| *phase == Phase::Forced) => Err(Closed::Transport),
            result = tokio::time::timeout(self.context.timeout, frame::write(writer, opcode, bytes)) => {
                match result {
                    Ok(Ok(())) => Ok(()),
                    _ => Err(Closed::Transport),
                }
            }
        }
    }
}

enum Status {
    Capacity,
    Unavailable,
}

impl From<StreamStop> for Closed {
    fn from(stop: StreamStop) -> Self {
        match stop {
            StreamStop::Shutdown => Self::Code(1001),
            StreamStop::Revoked => Self::Code(4003),
        }
    }
}
