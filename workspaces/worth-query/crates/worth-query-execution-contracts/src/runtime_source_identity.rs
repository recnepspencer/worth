#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorthQueryRuntimeSourceIdentity([u8; 32]);

impl WorthQueryRuntimeSourceIdentity {
    pub const fn new(identity: [u8; 32]) -> Self {
        Self(identity)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}
