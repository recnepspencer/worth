//! A fixed transport worker. It owns only packet bytes and one transport
//! callback. The caller retains all authority and interprets each reply.
use std::{
    future::poll_fn,
    sync::{
        mpsc::{sync_channel, SyncSender, TrySendError},
        Arc, Mutex, Weak,
    },
    task::{Poll, Waker},
};

struct Reply {
    value: Option<Option<Vec<u8>>>,
    wake: Waker,
}
struct Packet {
    data: Vec<u8>,
    reply: Weak<Mutex<Reply>>,
}

impl Packet {
    fn deliver(self, exchange: &dyn Fn(&[u8]) -> Option<Vec<u8>>) {
        if self.reply.strong_count() == 0 {
            return;
        }
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| exchange(&self.data)))
                .unwrap_or_default();
        let Some(response) = self.reply.upgrade() else {
            return;
        };
        let wake = {
            let mut reply = response
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            reply.value = Some(result);
            reply.wake.clone()
        };
        wake.wake();
    }
}

/// One in-flight exchange and at most one waiting packet. Saturation
/// reports an unavailable endpoint without blocking other endpoints.
pub struct PacketLane {
    signal: SyncSender<()>,
    waiting: Arc<Mutex<Option<Packet>>>,
}

impl PacketLane {
    pub fn start(
        exchange: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static,
    ) -> std::io::Result<Self> {
        // Queue a wake, not the packet. A cancelled future drops its only
        // strong reference immediately, even when the worker is in I/O.
        let (signal, jobs) = sync_channel(1);
        let waiting = Arc::new(Mutex::new(None::<Packet>));
        let inbox = waiting.clone();
        std::thread::Builder::new()
            .name("worth-packet".into())
            .spawn(move || {
                for () in jobs {
                    let job = inbox
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    let Some(job) = job else {
                        continue;
                    };
                    job.deliver(&exchange);
                }
            })?;
        Ok(Self { signal, waiting })
    }

    pub async fn exchange(&self, packet: Vec<u8>) -> Option<Vec<u8>> {
        let mut data = Some(packet);
        let mut pending = None::<Arc<Mutex<Reply>>>;
        poll_fn(|cx| {
            if let Some(data) = data.take() {
                let reply = Arc::new(Mutex::new(Reply {
                    value: None,
                    wake: cx.waker().clone(),
                }));
                let mut slot = self
                    .waiting
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if slot
                    .as_ref()
                    .is_some_and(|job| job.reply.strong_count() != 0)
                {
                    return Poll::Ready(None);
                }
                *slot = Some(Packet {
                    data,
                    reply: Arc::downgrade(&reply),
                });
                pending = Some(reply);
                // Full means the worker already has a notification for
                // this slot. It will pick up the replacement under the lock.
                return match self.signal.try_send(()) {
                    Ok(()) | Err(TrySendError::Full(())) => Poll::Pending,
                    Err(TrySendError::Disconnected(())) => Poll::Ready(None),
                };
            }
            let Some(reply) = &pending else {
                return Poll::Ready(None);
            };
            let mut reply = reply
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            reply.wake.clone_from(cx.waker());
            reply.value.take().map_or(Poll::Pending, Poll::Ready)
        })
        .await
    }
}
