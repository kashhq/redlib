//! How much heap a parsed JSON document holds: about four times its text, since every object is a
//! B-tree of fixed-size nodes. Used by `client` to bound its caches in bytes.

use serde_json::{Map, Value};
use std::mem::size_of;

/// A std B-tree node always has room for this many entries.
const NODE_SLOTS: usize = 11;
/// Entries a node holds on average: a full node splits in half, then fills again.
const NODE_FILL: usize = 8;

/// An estimate of the heap bytes `value` owns, not counting `value` itself.
pub(crate) fn heap_bytes(value: &Value) -> usize {
	match value {
		Value::Null | Value::Bool(_) | Value::Number(_) => 0,
		Value::String(text) => text.capacity(),
		Value::Array(items) => items.capacity() * size_of::<Value>() + items.iter().map(heap_bytes).sum::<usize>(),
		Value::Object(map) => object_bytes(map),
	}
}

fn object_bytes(map: &Map<String, Value>) -> usize {
	let nodes = map.len().div_ceil(NODE_FILL) * NODE_SLOTS * (size_of::<String>() + size_of::<Value>());
	nodes + map.iter().map(|(key, value)| key.capacity() + heap_bytes(value)).sum::<usize>()
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;

	#[test]
	fn weight_counts_text_items_and_object_nodes() {
		assert_eq!(heap_bytes(&json!(null)) + heap_bytes(&json!(1.5)) + heap_bytes(&json!({})), 0);
		assert!(heap_bytes(&json!("x".repeat(1000))) >= 1000);
		let small = json!({"a": 1});
		assert!(heap_bytes(&small) > 500, "one entry still costs a whole node");
		let nested = json!({"a": [small.clone(), small.clone()]});
		assert!(heap_bytes(&nested) > 3 * heap_bytes(&small));
	}
}
