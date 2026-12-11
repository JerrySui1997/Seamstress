//! Immutable replies shared by waiters, receipts and transport serialization.
use crate::asset::stabilization::control::ScratchPermit;
use serde::{Serialize, Serializer, ser::SerializeMap};
use serde_json::Value;
use std::sync::{Arc, mpsc};

#[derive(Clone)]
pub struct SharedReply(Arc<Payload>);
struct Payload {
    body: Option<Body>,
    retirement: Option<super::disposal::Ticket>,
}
pub(super) struct Body {
    result: Result<Value, String>,
    receipt: Option<SharedReply>,
    _capacity: Option<ScratchPermit>,
    bytes: usize,
}
impl Body {
    pub(super) fn destroy(mut self) -> Option<ScratchPermit> {
        let capacity = self._capacity.take();
        drop(self);
        capacity
    }
}
impl std::ops::Deref for Payload {
    type Target = Body;
    fn deref(&self) -> &Body {
        self.body.as_ref().expect("Live reply body")
    }
}
impl Drop for Payload {
    fn drop(&mut self) {
        if let Some(ticket) = self.retirement.take() {
            ticket.reply(self.body.take().unwrap());
        }
    }
}
impl SharedReply {
    pub fn from_owned(result: Result<Value, String>) -> Self {
        Self(Arc::new(Payload {
            body: Some(Body {
                result,
                receipt: None,
                _capacity: None,
                bytes: 0,
            }),
            retirement: None,
        }))
    }
    pub(crate) fn charged(
        result: Result<Value, String>,
        capacity: ScratchPermit,
        bytes: usize,
        retirement: super::disposal::Ticket,
    ) -> Self {
        Self(Arc::new(Payload {
            body: Some(Body {
                result,
                receipt: None,
                _capacity: Some(capacity),
                bytes,
            }),
            retirement: Some(retirement),
        }))
    }
    pub(crate) fn status(
        fields: Value,
        receipt: Option<Self>,
        capacity: ScratchPermit,
        bytes: usize,
    ) -> Result<Self, String> {
        let retirement = super::disposal::Ticket::new()?;
        Ok(Self(Arc::new(Payload {
            body: Some(Body {
                result: Ok(fields),
                receipt,
                _capacity: Some(capacity),
                bytes,
            }),
            retirement: Some(retirement),
        })))
    }
    /// Borrow response fields for scalar native completion callbacks. A status
    /// reply keeps its nested receipt separately and serializes it by reference.
    pub fn success_fields(&self) -> Option<&Value> {
        self.0.result.as_ref().ok()
    }
    pub fn error(&self) -> Option<&str> {
        self.0.result.as_ref().err().map(String::as_str)
    }
    /// Explicit caller-owned convenience boundary. Real hosts serialize/forward
    /// SharedReply directly and never materialize this copy.
    pub fn to_owned_result(&self) -> Result<Value, String> {
        let mut value = self.0.result.clone()?;
        if let Some(receipt) = &self.0.receipt {
            match receipt.to_owned_result() {
                Ok(result) => value["result"] = result,
                Err(error) => value["error"] = Value::String(error),
            }
        }
        Ok(value)
    }
    pub(crate) fn allocation_bytes(heap: usize) -> usize {
        // Arc's strong/weak counters and the complete retained payload header.
        heap.saturating_add(std::mem::size_of::<Payload>())
            .saturating_add(super::disposal::Ticket::bytes())
            .saturating_add(2 * std::mem::size_of::<usize>())
    }
    pub(crate) fn retained_bytes(&self) -> usize {
        self.0
            .bytes
            .saturating_add(self.0.receipt.as_ref().map_or(0, Self::retained_bytes))
    }
    #[cfg(test)]
    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl std::fmt::Debug for SharedReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedReply")
            .field("success", &self.0.result.is_ok())
            .field("retained_bytes", &self.0.bytes)
            .finish()
    }
}
struct BorrowedValue<'a>(&'a SharedReply);
impl Serialize for BorrowedValue<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let value = self
            .0
            .success_fields()
            .ok_or_else(|| serde::ser::Error::custom("Expected successful reply"))?;
        let Some(receipt) = &self.0.0.receipt else {
            return value.serialize(serializer);
        };
        let fields = value
            .as_object()
            .ok_or_else(|| serde::ser::Error::custom("Expected status fields"))?;
        let mut map = serializer.serialize_map(Some(fields.len() + 1))?;
        for (key, value) in fields {
            map.serialize_entry(key, value)?;
        }
        match receipt.error() {
            Some(error) => map.serialize_entry("error", error)?,
            None => map.serialize_entry("result", &BorrowedValue(receipt))?,
        }
        map.end()
    }
}
impl Serialize for SharedReply {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(if self.error().is_some() { 3 } else { 2 }))?;
        match self.error() {
            Some(error) => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("error", error)?;
                map.serialize_entry("error_code", crate::cli::error_code(error))?;
            }
            None => {
                map.serialize_entry("ok", &true)?;
                map.serialize_entry("result", &BorrowedValue(self))?;
            }
        }
        map.end()
    }
}
#[derive(Clone)]
pub enum ReplySender {
    Shared(mpsc::Sender<SharedReply>),
    Owned(mpsc::Sender<Result<Value, String>>),
}
impl From<mpsc::Sender<Result<Value, String>>> for ReplySender {
    fn from(sender: mpsc::Sender<Result<Value, String>>) -> Self {
        Self::Owned(sender)
    }
}
/// The receiver closed before it could accept the reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyDisconnected;
impl std::fmt::Display for ReplyDisconnected {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Reply receiver disconnected")
    }
}
impl std::error::Error for ReplyDisconnected {}

impl ReplySender {
    pub fn send(&self, result: Result<Value, String>) -> Result<(), ReplyDisconnected> {
        match self {
            Self::Shared(sender) => sender
                .send(SharedReply::from_owned(result))
                .map_err(|_| ReplyDisconnected),
            Self::Owned(sender) => sender.send(result).map_err(|_| ReplyDisconnected),
        }
    }
    pub fn send_shared(&self, result: SharedReply) -> Result<(), ReplyDisconnected> {
        match self {
            Self::Shared(sender) => sender.send(result).map_err(|_| ReplyDisconnected),
            Self::Owned(sender) => sender
                .send(result.to_owned_result())
                .map_err(|_| ReplyDisconnected),
        }
    }
}
pub fn reply_channel() -> (ReplySender, mpsc::Receiver<SharedReply>) {
    let (sender, receiver) = mpsc::channel();
    (ReplySender::Shared(sender), receiver)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnected_shared_sender_retires_payload_off_owner() {
        let budget = crate::asset::stabilization::control::ScratchBudget::default();
        let text = "payload".repeat(16384);
        let watched = crate::allocation_probe::watch_deallocation(text.as_ptr());
        let bytes = SharedReply::allocation_bytes(text.capacity());
        let reply = SharedReply::charged(
            Ok(Value::String(text)),
            budget.reserve(bytes).unwrap(),
            bytes,
            crate::bridge::disposal::Ticket::new().unwrap(),
        );
        let (sender, receiver) = reply_channel();
        drop(receiver);
        assert_eq!(sender.send_shared(reply), Err(ReplyDisconnected));
        assert_ne!(watched.destroyed_on(), std::thread::current().id());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while budget.retained_bytes() != 0 {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(sender.send(Err("closed".into())), Err(ReplyDisconnected));
        assert_eq!(ReplyDisconnected.to_string(), "Reply receiver disconnected");
    }
}
