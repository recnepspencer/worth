use crate::facade::RuntimeBridge;
use crate::signal_runtime::BridgeSignalRuntime;
use worth_signal::facade::SignalError;

impl RuntimeBridge {
    pub(super) fn with_signal_source<T>(
        &self,
        operation: impl FnOnce(&mut BridgeSignalRuntime) -> Result<T, SignalError>,
    ) -> Result<T, SignalError> {
        self.signal_runtime_custody
            .with_runtime(operation)
            .map_err(|error| {
                SignalError::invalid_input(format!("Bridge Signal owner is unavailable: {error:?}"))
            })?
    }
}
