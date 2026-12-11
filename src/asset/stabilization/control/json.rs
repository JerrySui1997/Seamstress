//! Capacity-bounded JSON preparation, shared by authoring and archive decode.
use super::{ScratchBudget, ScratchPermit};
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};
use std::{fmt, mem::size_of};

// BTreeMap does not expose capacity. Charge a conservative node bound, including
// internal edges, alongside exact Vec and String capacities.
fn map_storage(entries: usize) -> usize {
    tree_storage::<String, Value>(entries)
}
pub(crate) fn tree_storage<K, V>(entries: usize) -> usize {
    if entries == 0 {
        return 0;
    }
    let nodes = if entries <= 11 {
        1
    } else {
        entries.div_ceil(6).saturating_mul(2).saturating_sub(1)
    };
    nodes.saturating_mul(16 + 11 * size_of::<(K, V)>() + 12 * size_of::<usize>())
}

pub(crate) fn json_heap(value: &Value, cancelled: &dyn Fn() -> bool) -> Result<usize, String> {
    if cancelled() {
        return Err("Preparation cancelled while accounting JSON".into());
    }
    let bytes = match value {
        Value::String(value) => value.capacity(),
        Value::Array(values) => {
            let mut bytes = values.capacity().saturating_mul(size_of::<Value>());
            for value in values {
                bytes = bytes.saturating_add(json_heap(value, cancelled)?);
            }
            bytes
        }
        Value::Object(values) => {
            let mut bytes = map_storage(values.len());
            for (key, value) in values {
                bytes = bytes.saturating_add(key.capacity());
                bytes = bytes.saturating_add(json_heap(value, cancelled)?);
            }
            bytes
        }
        _ => 0,
    };
    Ok(bytes)
}

/// Serialize a borrowed response into a charged bounded wire buffer, then
/// admit each JSON container before decoding it into the retained result.
pub(crate) fn serialized_value<T: serde::Serialize>(
    value: &T,
    limit: usize,
    budget: &ScratchBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Value, ScratchPermit), String> {
    struct Encoded<'a> {
        bytes: Vec<u8>,
        capacity: ScratchPermit,
        limit: usize,
        cancelled: &'a dyn Fn() -> bool,
    }
    impl std::io::Write for Encoded<'_> {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if (self.cancelled)() {
                return Err(std::io::Error::other(
                    "Preparation cancelled while serializing response",
                ));
            }
            let needed = self
                .bytes
                .len()
                .checked_add(bytes.len())
                .filter(|size| *size <= self.limit)
                .ok_or_else(|| std::io::Error::other("Prepared response exceeds limit"))?;
            if needed > self.bytes.capacity() {
                let capacity = needed.next_power_of_two().min(self.limit);
                self.capacity
                    .resize(capacity)
                    .map_err(std::io::Error::other)?;
                self.bytes
                    .try_reserve_exact(capacity - self.bytes.len())
                    .map_err(std::io::Error::other)?;
                self.capacity
                    .resize(self.bytes.capacity())
                    .map_err(std::io::Error::other)?;
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut encoded = Encoded {
        bytes: Vec::new(),
        capacity: budget.reserve(0)?,
        limit,
        cancelled,
    };
    // Match serde_json::to_value's exact f32-to-f64 promotion. The default
    // text formatter emits f32-shortest decimals, which would change the
    // public Value after parsing. Typed digest serialization stays separate.
    struct ValueFormatter;
    impl serde_json::ser::Formatter for ValueFormatter {
        fn write_f32<W: ?Sized + std::io::Write>(
            &mut self,
            writer: &mut W,
            value: f32,
        ) -> std::io::Result<()> {
            serde_json::ser::Formatter::write_f64(
                &mut serde_json::ser::CompactFormatter,
                writer,
                f64::from(value),
            )
        }
    }
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut encoded,
            ValueFormatter,
        ))
        .map_err(|error| error.to_string())?;
    parse_json(&encoded.bytes, budget, cancelled)
}

struct Allocation<'a> {
    permit: ScratchPermit,
    bytes: usize,
    operations: usize,
    cancelled: &'a dyn Fn() -> bool,
}
impl Allocation<'_> {
    fn check<E: Error>(&mut self) -> Result<(), E> {
        self.operations += 1;
        if self.operations.is_multiple_of(256) && (self.cancelled)() {
            return Err(E::custom("Preparation cancelled while decoding JSON"));
        }
        Ok(())
    }
    fn grow<E: Error>(&mut self, bytes: usize) -> Result<(), E> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or_else(|| E::custom("JSON capacity overflow"))?;
        self.permit.resize(self.bytes).map_err(E::custom)
    }
    fn release<E: Error>(&mut self, bytes: usize) -> Result<(), E> {
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or_else(|| E::custom("JSON capacity accounting mismatch"))?;
        self.permit.resize(self.bytes).map_err(E::custom)
    }
}

struct KeySeed<'a, 'b>(&'a mut Allocation<'b>);
impl<'de> DeserializeSeed<'de> for KeySeed<'_, '_> {
    type Value = String;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<String, D::Error> {
        self.0.check()?;
        deserializer.deserialize_str(self)
    }
}
impl<'de> Visitor<'de> for KeySeed<'_, '_> {
    type Value = String;
    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON object key")
    }
    fn visit_str<E: Error>(self, value: &str) -> Result<String, E> {
        self.0.grow::<E>(value.len())?;
        let key = value.to_owned();
        self.0.grow::<E>(key.capacity() - value.len())?;
        Ok(key)
    }
}

struct ValueSeed<'a, 'b>(&'a mut Allocation<'b>);
impl<'de> DeserializeSeed<'de> for ValueSeed<'_, '_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.0.check()?;
        deserializer.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for ValueSeed<'_, '_> {
    type Value = Value;
    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a capacity-bounded JSON value")
    }
    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }
    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }
    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }
    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("Non-finite JSON number"))
    }
    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        self.0.grow::<E>(value.len())?;
        let owned = value.to_owned();
        self.0.grow::<E>(owned.capacity() - value.len())?;
        Ok(Value::String(owned))
    }
    fn visit_string<E: Error>(self, value: String) -> Result<Value, E> {
        self.0.grow::<E>(value.capacity())?;
        Ok(Value::String(value))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(ValueSeed(&mut *self.0))? {
            if values.len() == values.capacity() {
                let previous = values.capacity();
                let capacity = previous
                    .max(2)
                    .checked_mul(2)
                    .ok_or_else(|| A::Error::custom("JSON array capacity overflow"))?;
                self.0
                    .grow::<A::Error>((capacity - previous).saturating_mul(size_of::<Value>()))?;
                values
                    .try_reserve_exact(capacity - values.len())
                    .map_err(A::Error::custom)?;
                self.0.grow::<A::Error>(
                    (values.capacity() - capacity).saturating_mul(size_of::<Value>()),
                )?;
            }
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = object.next_key_seed(KeySeed(&mut *self.0))? {
            let key_bytes = key.capacity();
            if !values.contains_key(&key) {
                self.0
                    .grow::<A::Error>(map_storage(values.len() + 1) - map_storage(values.len()))?;
            }
            let value = object.next_value_seed(ValueSeed(&mut *self.0))?;
            if let Some(previous) = values.insert(key, value) {
                let released = json_heap(&previous, self.0.cancelled).map_err(A::Error::custom)?;
                drop(previous);
                // BTreeMap retains its original equal key and drops this new key.
                self.0
                    .release::<A::Error>(released.saturating_add(key_bytes))?;
            }
        }
        Ok(Value::Object(values))
    }
}

// serde_json's escape decoder retains a growable scratch buffer. Bound it from
// the longest encoded string before entering the parser. This scan allocates no
// decoded strings, and JSON syntax remains the parser's responsibility.
fn parser_capacity(bytes: &[u8], cancelled: &dyn Fn() -> bool) -> Result<usize, String> {
    let mut start = None;
    let mut escaped = false;
    let mut maximum = 0usize;
    for (index, byte) in bytes.iter().enumerate() {
        if index % 256 == 0 && cancelled() {
            return Err("Preparation cancelled before JSON decode".into());
        }
        if let Some(first) = start {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                maximum = maximum.max(index - first);
                start = None;
            }
        } else if *byte == b'"' {
            start = Some(index + 1);
        }
    }
    if let Some(first) = start {
        maximum = maximum.max(bytes.len() - first);
    }
    Ok(if maximum == 0 {
        0
    } else {
        maximum
            .max(128)
            .checked_next_power_of_two()
            .ok_or("JSON parser capacity overflow")?
    })
}

pub(crate) fn parse_json(
    bytes: &[u8],
    budget: &ScratchBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Value, ScratchPermit), String> {
    let _parser = budget.reserve(parser_capacity(bytes, cancelled)?)?;
    let mut allocation = Allocation {
        permit: budget.reserve(size_of::<Value>())?,
        bytes: size_of::<Value>(),
        operations: 0,
        cancelled,
    };
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let value = ValueSeed(&mut allocation)
        .deserialize(&mut parser)
        .map_err(|error| error.to_string())?;
    parser.end().map_err(|error| error.to_string())?;
    if cancelled() {
        return Err("Preparation cancelled after JSON decode".into());
    }
    Ok((value, allocation.permit))
}

// Archive v4/v5 metadata keeps its existing archive ownership. Only new-tag
// path JSON and its simultaneously decoded typed buffers enter preparation.
// RawValue borrows each path field, so `space` may occur after `dabs` without
// allocating the dab array before deciding which ledger owns it.
#[derive(Clone, Copy)]
enum ArchiveContext {
    Manifest,
    Document,
    Asset,
    Sets,
    Set,
    Layers,
    Layer,
    Container,
    Strokes,
    Stroke,
    Path,
}
struct ArchiveAllocation<'a> {
    json: Allocation<'a>,
    typed: ScratchPermit,
    typed_bytes: usize,
}
struct ArchiveSeed<'a, 'b> {
    allocation: &'a mut ArchiveAllocation<'b>,
    context: ArchiveContext,
}
impl<'de> DeserializeSeed<'de> for ArchiveSeed<'_, '_> {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.allocation.json.check()?;
        deserializer.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for ArchiveSeed<'_, '_> {
    type Value = Value;
    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("archive metadata container")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut sequence: A) -> Result<Value, A::Error> {
        let child = match self.context {
            ArchiveContext::Sets => ArchiveContext::Set,
            ArchiveContext::Layers => ArchiveContext::Layer,
            ArchiveContext::Strokes => ArchiveContext::Stroke,
            _ => return Err(A::Error::custom("Invalid archive metadata sequence")),
        };
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(ArchiveSeed {
            allocation: self.allocation,
            context: child,
        })? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut object: A) -> Result<Value, A::Error> {
        if matches!(self.context, ArchiveContext::Path) {
            let mut fields = Vec::new();
            while let Some(key) = object.next_key::<String>()? {
                self.allocation.json.check()?;
                let raw = object.next_value::<&'de serde_json::value::RawValue>()?;
                fields.push((key, raw));
            }
            let space = fields
                .iter()
                .rev()
                .find(|(key, _)| key == "space")
                .map(|(_, raw)| serde_json::from_str::<String>(raw.get()))
                .transpose()
                .map_err(A::Error::custom)?;
            let resolved = matches!(
                space.as_deref(),
                Some("uv_stabilized" | "surface_stabilized")
            );
            let mut values = Map::new();
            for (key, raw) in fields {
                let value = if resolved {
                    let old = values.len();
                    if !values.contains_key(&key) {
                        self.allocation.json.grow::<A::Error>(
                            key.capacity() + map_storage(old + 1) - map_storage(old),
                        )?;
                    }
                    let _parser = self
                        .allocation
                        .json
                        .permit
                        .budget
                        .reserve(
                            parser_capacity(raw.get().as_bytes(), self.allocation.json.cancelled)
                                .map_err(A::Error::custom)?,
                        )
                        .map_err(A::Error::custom)?;
                    let mut parser = serde_json::Deserializer::from_str(raw.get());
                    let value = ValueSeed(&mut self.allocation.json)
                        .deserialize(&mut parser)
                        .map_err(A::Error::custom)?;
                    parser.end().map_err(A::Error::custom)?;
                    value
                } else {
                    serde_json::from_str(raw.get()).map_err(A::Error::custom)?
                };
                if let Some(previous) = values.insert(key, value)
                    && resolved
                {
                    let released = json_heap(&previous, self.allocation.json.cancelled)
                        .map_err(A::Error::custom)?;
                    drop(previous);
                    self.allocation.json.release::<A::Error>(released)?;
                }
            }
            if resolved {
                use crate::asset::stabilization::{InputPoint, SurfaceDab, UvDab};
                let input = values
                    .get("input")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let dabs = values
                    .get("dabs")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                if input > 100_000 || dabs > 100_000 {
                    return Err(A::Error::custom("Stabilized archive record limit reached"));
                }
                let dab_size = if space.as_deref() == Some("uv_stabilized") {
                    size_of::<UvDab>()
                } else {
                    size_of::<SurfaceDab>()
                };
                let hash = values
                    .get("mesh_hash")
                    .and_then(Value::as_str)
                    .map_or(0, str::len);
                let bytes = input
                    .saturating_mul(size_of::<InputPoint>())
                    .saturating_add(dabs.saturating_mul(dab_size))
                    .saturating_add(hash);
                self.allocation.typed_bytes = self.allocation.typed_bytes.saturating_add(bytes);
                self.allocation
                    .typed
                    .resize(self.allocation.typed_bytes)
                    .map_err(A::Error::custom)?;
            }
            return Ok(Value::Object(values));
        }
        let mut values = Map::new();
        while let Some(key) = object.next_key::<String>()? {
            self.allocation.json.check()?;
            let context = match (self.context, key.as_str()) {
                (ArchiveContext::Manifest, "document") => Some(ArchiveContext::Document),
                (ArchiveContext::Document, "asset") => Some(ArchiveContext::Asset),
                (ArchiveContext::Asset, "texture_sets") => Some(ArchiveContext::Sets),
                (ArchiveContext::Set, "layers") => Some(ArchiveContext::Layers),
                (ArchiveContext::Layer, "operation" | "mask") => Some(ArchiveContext::Container),
                (ArchiveContext::Container, "strokes") => Some(ArchiveContext::Strokes),
                (ArchiveContext::Stroke, "path") => Some(ArchiveContext::Path),
                _ => None,
            };
            let value = match context {
                Some(context) => object.next_value_seed(ArchiveSeed {
                    allocation: self.allocation,
                    context,
                })?,
                None => object.next_value()?,
            };
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}
pub(crate) fn archive_manifest(
    bytes: &[u8],
    budget: &ScratchBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Value, ScratchPermit, ScratchPermit), String> {
    let mut allocation = ArchiveAllocation {
        json: Allocation {
            permit: budget.reserve(0)?,
            bytes: 0,
            operations: 0,
            cancelled,
        },
        typed: budget.reserve(0)?,
        typed_bytes: 0,
    };
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let value = ArchiveSeed {
        allocation: &mut allocation,
        context: ArchiveContext::Manifest,
    }
    .deserialize(&mut parser)
    .map_err(|error| error.to_string())?;
    parser.end().map_err(|error| error.to_string())?;
    if cancelled() {
        return Err("Archive preparation cancelled".into());
    }
    Ok((value, allocation.json.permit, allocation.typed))
}

#[cfg(test)]
mod response_tests {
    use super::*;

    #[test]
    fn bounded_response_preserves_direct_value_numeric_semantics() {
        #[derive(serde::Serialize)]
        struct Response {
            values: Vec<f32>,
            fractions: Vec<f64>,
            identity: u64,
        }
        let response = Response {
            values: vec![0.1, 0.8, 1e-30, 1e-40, f32::MIN_POSITIVE, f32::MAX, -0.0],
            fractions: vec![1.0 / 3.0, f64::MIN_POSITIVE, -0.0],
            identity: u64::MAX,
        };
        let expected = serde_json::to_value(&response).unwrap();
        let budget = ScratchBudget::default();
        let (actual, capacity) = serialized_value(&response, 4096, &budget, &|| false).unwrap();
        assert_eq!(actual, expected);
        assert_eq!(
            serde_json::to_vec(&actual).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        assert!(budget.retained_bytes() > 0);
        drop(actual);
        drop(capacity);
        assert_eq!(budget.retained_bytes(), 0);
    }
}
