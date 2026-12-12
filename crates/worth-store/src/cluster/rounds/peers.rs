//! The round owner polls both authenticated exchanges. The first valid
//! quorum ends the round. Dropping the other future discards late bytes,
//! including any continuation for object transfer or suffix repair.
use super::{Error, Exchange, MemberKey};
use std::{
    future::{poll_fn, Future},
    pin::pin,
    sync::{
        mpsc::{sync_channel, SyncSender},
        Arc,
    },
    task::{Context, Poll, Wake, Waker},
};
use worth_exec::PacketLane;

struct Ready(SyncSender<()>);
impl Wake for Ready {
    fn wake(self: Arc<Self>) {
        let _signal = self.0.try_send(());
    }
}
pub(super) fn wait<T>(future: impl Future<Output = T>) -> T {
    let (signal, ready) = sync_channel(1);
    let wake = Waker::from(Arc::new(Ready(signal)));
    let mut cx = Context::from_waker(&wake);
    let mut job = pin!(future);
    loop {
        if let Poll::Ready(value) = job.as_mut().poll(&mut cx) {
            return value;
        }
        let _signal = ready.recv();
    }
}

#[derive(Clone, Copy)]
pub(super) struct Peer<'a> {
    pub key: MemberKey,
    pub lane: Option<&'a PacketLane>,
}
impl Peer<'_> {
    pub fn direct(key: MemberKey) -> Self {
        Self { key, lane: None }
    }
}
pub(super) struct Pair([(MemberKey, PacketLane); 2]);
impl Pair {
    pub fn open([a, b]: [MemberKey; 2], exchange: &Arc<Exchange>) -> Result<Self, Error> {
        let start = |key| {
            let send = exchange.clone();
            PacketLane::start(move |data| send(key, data)).map_err(|_| Error::Exhausted)
        };
        Ok(Self([(a, start(a)?), (b, start(b)?)]))
    }
    pub fn first<T>(
        &self,
        attempt: impl AsyncFn(Peer<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let [left, right] = self.0.each_ref().map(|(key, lane)| Peer {
            key: *key,
            lane: Some(lane),
        });
        let mut failure = Error::ForeignCommit;
        let mut jobs = [Some(pin!(attempt(left))), Some(pin!(attempt(right)))];
        wait(poll_fn(|cx| {
            for slot in &mut jobs {
                if let Some(job) = slot
                    && let Poll::Ready(result) = job.as_mut().poll(cx)
                {
                    *slot = None;
                    match result {
                        Ok(value) => return Poll::Ready(Ok(value)),
                        Err(Error::ClockAhead) => failure = Error::ClockAhead,
                        Err(_) => {}
                    }
                }
            }
            if jobs.iter().all(Option::is_none) {
                Poll::Ready(Err(failure.clone()))
            } else {
                Poll::Pending
            }
        }))
    }
}
