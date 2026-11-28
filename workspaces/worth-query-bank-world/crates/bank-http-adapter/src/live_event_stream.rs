//! Drains the event channel before yielding the one terminal event.
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::{mpsc, oneshot};
use tokio_stream::Stream;

pub struct BankLiveEventStream<Event> {
    events: mpsc::Receiver<Event>,
    terminal: oneshot::Receiver<Event>,
    events_closed: bool,
    terminal_closed: bool,
}

impl<Event> Stream for BankLiveEventStream<Event> {
    type Item = Event;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if !self.events_closed {
            match self.events.poll_recv(context) {
                Poll::Ready(Some(event)) => return Poll::Ready(Some(event)),
                Poll::Ready(None) => self.events_closed = true,
                Poll::Pending => return Poll::Pending,
            }
        }
        if self.terminal_closed {
            return Poll::Ready(None);
        }
        match Pin::new(&mut self.terminal).poll(context) {
            Poll::Ready(result) => {
                self.terminal_closed = true;
                Poll::Ready(result.ok())
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl<Event> BankLiveEventStream<Event> {
    pub fn new(events: mpsc::Receiver<Event>, terminal: oneshot::Receiver<Event>) -> Self {
        Self {
            events,
            terminal,
            events_closed: false,
            terminal_closed: false,
        }
    }
}
