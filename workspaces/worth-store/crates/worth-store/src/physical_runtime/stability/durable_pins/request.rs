//! Request-funded operations on the same durable pin table and journal.
use super::{
    classify, AppendFate, PhysicalRootPinReceipt, PhysicalRootPinWrite, PhysicalRootPins,
    RootPinEvent,
};
use crate::physical_runtime::{
    OrderedJournalOperationFailure, OrderedJournalPublication, OrderedJournalPublicationFailure,
    PhysicalMutationDeadline,
};
use crate::pin_table::{RootPinDenial, RootPinDropPolicy, RootPinId, RootPinState};
use std::{error::Error, fmt};
use worth_execution::{ExecutionInterruptionViewDenial, ExecutionRequest, WorkCeilingDenial};
use worth_store_ordered_journal::facade::OrderedJournalName;

#[derive(Debug)]
pub enum PhysicalRootPinRequestDenial {
    Request(WorkCeilingDenial),
    Allocation(worth_execution::ExecutionAllocationDenial),
    Pin(RootPinDenial),
}

impl fmt::Display for PhysicalRootPinRequestDenial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(cause) => cause.fmt(f),
            Self::Allocation(cause) => cause.fmt(f),
            Self::Pin(cause) => f.write_str(match cause {
                RootPinDenial::Shutdown(_) => "the physical runtime is shutting down",
                RootPinDenial::PinNotFound => "Store pin was not found",
                RootPinDenial::DuplicatePin => "Store pin identity is already present",
                RootPinDenial::ParentPinNotActive => "Store parent pin is not active",
                RootPinDenial::LeaseExpired => "Store pin has expired",
                RootPinDenial::PinnedByChild => "Store pin has an active child",
                RootPinDenial::StorageIndeterminate => "Store pin publication requires recovery",
                RootPinDenial::CounterOverflow | RootPinDenial::PinIdentityExhausted => {
                    "Store pin capacity is exhausted"
                }
                RootPinDenial::PayloadTooLarge => "Store pin payload exceeds its bound",
                RootPinDenial::PinsUnavailable
                | RootPinDenial::ReclaimFenced
                | RootPinDenial::StorageUnavailable => "Store pin publication is unavailable",
            }),
        }
    }
}

impl Error for PhysicalRootPinRequestDenial {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Request(cause) => Some(cause),
            Self::Allocation(cause) => Some(cause),
            Self::Pin(_) => None,
        }
    }
}

type Denial = PhysicalRootPinRequestDenial;

impl PhysicalRootPins<'_> {
    pub fn pin_current_in(
        &self,
        request: &ExecutionRequest<'_, '_>,
        parent: Option<RootPinId>,
        policy: RootPinDropPolicy,
        payload: &[u8],
        write: PhysicalRootPinWrite,
    ) -> Result<PhysicalRootPinReceipt, Denial> {
        if payload.len() > super::MAXIMUM_PIN_PAYLOAD_BYTES {
            return Err(Denial::Pin(RootPinDenial::PayloadTooLarge));
        }
        let _payload = request
            .reserve_retained_memory(payload.len() as u64 * 2)
            .map_err(Denial::Request)?;
        self.write_in(request, write, |append| {
            self.pin_current_with(parent, policy, payload.to_vec(), append)
        })
    }

    /// Every durable expiry step is charged separately. Retry resumes an
    /// already committed transition without dropping its root protection.
    pub fn expire_in(
        &self,
        request: &ExecutionRequest<'_, '_>,
        pin: RootPinId,
        write: PhysicalRootPinWrite,
    ) -> Result<RootPinState, Denial> {
        self.write_in(request, write, |append| self.expire_with(pin, append))
    }

    fn write_in<T>(
        &self,
        request: &ExecutionRequest<'_, '_>,
        write: PhysicalRootPinWrite,
        operation: impl FnOnce(
            &mut dyn FnMut(&RootPinEvent) -> Result<(), AppendFate>,
        ) -> Result<T, RootPinDenial>,
    ) -> Result<T, Denial> {
        request.consult().map_err(Denial::Request)?;
        let mut refusal = None;
        let mut settled = None;
        let scope = request.in_scope(|lease| {
            settled = Some(operation(&mut |event| {
                self.append_in(event, write, request, lease)
                    .map_err(|cause| match cause {
                        WriteStop::Admission(cause) => {
                            refusal = Some(cause);
                            AppendFate::NoEffect
                        }
                        WriteStop::Publication(fate) => fate,
                    })
            }));
        });
        if let Some(cause) = refusal {
            return Err(cause);
        }
        match settled {
            Some(result) => result.map_err(Denial::Pin),
            None => {
                scope.map_err(Denial::Request)?;
                Err(Denial::Pin(RootPinDenial::StorageUnavailable))
            }
        }
    }

    fn append_in(
        &self,
        event: &RootPinEvent,
        write: PhysicalRootPinWrite,
        request: &ExecutionRequest<'_, '_>,
        lease: Option<&worth_execution::ExecutionResourceLease<'_>>,
    ) -> Result<(), WriteStop> {
        use WriteStop::{Admission, Publication};
        let no_effect = || Publication(AppendFate::NoEffect);
        let interruption = admission(request, lease).map_err(Admission)?;
        let _encoding = request
            .reserve_retained_memory(super::event::MAXIMUM_PIN_ENTRY_BYTES * 2)
            .map_err(|cause| Admission(Denial::Request(cause)))?;
        let journal = self
            .serving
            .ordered_journal(OrderedJournalName::physical_root_pins())
            .map_err(|_| no_effect())?;
        let head = journal
            .head()
            .map_err(|_| no_effect())?
            .map_or(0, |entry| entry.position());
        let position = head.checked_add(1).ok_or_else(no_effect)?;
        let deadline = deadline(request, write).map_err(Admission)?;
        let publication = OrderedJournalPublication::new_for_request(
            position,
            &event.encode(),
            write.placement,
            deadline,
            request,
        )
        .map_err(|cause| Admission(Denial::Request(cause)))?;
        journal
            .publish_after_writer_in(publication, interruption)
            .map(|_| ())
            .map_err(classify_request)
    }
}

enum WriteStop {
    Admission(Denial),
    Publication(AppendFate),
}

fn admission(
    request: &ExecutionRequest<'_, '_>,
    lease: Option<&worth_execution::ExecutionResourceLease<'_>>,
) -> Result<worth_execution::ExecutionInterruptionView, Denial> {
    let (view, _) = request
        .run_native_with_checkpoint(|context| {
            if context.has_accounting() {
                // Account for the capped pin payload, its framed copy and hashing.
                context
                    .checkpoint(super::event::MAXIMUM_PIN_ENTRY_BYTES * 4)
                    .map_err(WorkCeilingDenial::Stopped)
                    .map_err(Denial::Request)?;
            }
            context
                .retain_interruption_view(lease)
                .map_err(|cause| match cause {
                    ExecutionInterruptionViewDenial::Request(cause) => Denial::Request(cause),
                    ExecutionInterruptionViewDenial::Backing(cause) => Denial::Allocation(cause),
                })
        })
        .map_err(Denial::Request)?;
    view
}

fn deadline(
    request: &ExecutionRequest<'_, '_>,
    write: PhysicalRootPinWrite,
) -> Result<PhysicalMutationDeadline, Denial> {
    let bound = write.deadline.signal_deadline().get();
    let milliseconds = request.deadline().map_or(bound, |deadline| {
        deadline.remaining().as_millis().min(u128::from(bound)) as u64
    });
    PhysicalMutationDeadline::after_milliseconds(milliseconds).ok_or(Denial::Request(
        WorkCeilingDenial::Stopped(worth_execution::MapKernelStop::DeadlineElapsed),
    ))
}

fn classify_request(cause: OrderedJournalPublicationFailure) -> WriteStop {
    if let Some(stop) = cause.request_stop_before_submission() {
        return WriteStop::Admission(Denial::Request(WorkCeilingDenial::Stopped(stop)));
    }
    if matches!(&cause, OrderedJournalPublicationFailure::OwnedStart(start)
        if matches!(start.as_ref(), OrderedJournalOperationFailure::Busy))
    {
        return WriteStop::Publication(AppendFate::NoEffect);
    }
    WriteStop::Publication(classify(cause))
}
