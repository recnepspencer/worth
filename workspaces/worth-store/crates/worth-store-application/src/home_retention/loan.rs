//! One reader loan a caller holds for as long as it reads.
use super::volatile::VolatileHomeRetention;
use super::{denial, owns_pin, root_pin, DurableHomeRetention};
use worth_runtime_world::facade::{PinId, PinScope, RetentionPortDenial};
use worth_store::physical_runtime::stability::durable_pins::PhysicalRootPinLoan;

/// Keeps its pin's roots reachable until dropped, across the pin's expiry.
#[derive(Debug)]
pub struct HomeFrontierLoan<'retention> {
    _custody: LoanCustody<'retention>,
}

#[derive(Debug)]
enum LoanCustody<'retention> {
    Directory {
        _loan: PhysicalRootPinLoan<'retention>,
    },
    Memory {
        _loan: VolatileLoan,
    },
}

#[derive(Debug)]
struct VolatileLoan {
    retention: VolatileHomeRetention,
    pin: PinId,
}

impl Drop for VolatileLoan {
    fn drop(&mut self) {
        self.retention.release_loan(self.pin);
    }
}

impl DurableHomeRetention {
    /// Admit a reader. An expiring pin refuses new readers.
    pub fn reader_loan(&self, pin: PinId) -> Result<HomeFrontierLoan<'_>, RetentionPortDenial> {
        let loan = self.pins()?.loan(root_pin(pin)).map_err(denial)?;
        Ok(HomeFrontierLoan {
            _custody: LoanCustody::Directory { _loan: loan },
        })
    }

    /// The live pins recorded under `scope`, in pin order.
    pub fn pins_in_scope(&self, scope: PinScope) -> Result<Vec<PinId>, RetentionPortDenial> {
        let pins = self.pins()?;
        Ok(pins
            .live_pin_ids()
            .into_iter()
            .filter(|&pin| owns_pin(&pins, pin))
            .filter(|&pin| {
                pins.payload(pin)
                    .and_then(|bytes| super::payload::decode(&bytes))
                    .is_some_and(|recorded| recorded.scope == scope)
            })
            .map(|pin| PinId::from_retention_owner(pin.ordinal()))
            .collect())
    }
}

impl VolatileHomeRetention {
    pub fn reader_loan(&self, pin: PinId) -> Result<HomeFrontierLoan<'_>, RetentionPortDenial> {
        self.hold_loan(pin)?;
        Ok(HomeFrontierLoan {
            _custody: LoanCustody::Memory {
                _loan: VolatileLoan {
                    retention: self.clone(),
                    pin,
                },
            },
        })
    }
}
