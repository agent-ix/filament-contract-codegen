//! Tokens shared by the parent and the embedded waiter on their private socket.

pub(super) const READY: u8 = 1;
pub(super) const GRANT: u8 = 2;
