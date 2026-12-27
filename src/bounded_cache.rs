//! A map bounded by the bytes it holds, not by how many entries: a cached Reddit document can be a
//! few KB or several MB, so an entry count says nothing about memory. Used by `swr_cache` (Reddit
//! JSON), `compression` (compressed bodies), `post` (rendered pages) and `client` (resolved links).
//! Not synchronized: each owner wraps it in a Mutex.

use log::{debug, warn};
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;
use tokio::time::Instant;

pub(crate) struct BoundedCache<K, V> {
	budget: usize,
	ttl: Duration,
	/// The bytes an entry holds on the heap, key included.
	weigh: fn(&K, &V) -> usize,
	entries: HashMap<K, Entry<V>>,
	held: usize,
	/// Counts uses, to order entries by recency; a clock would tie.
	uses: u64,
}

struct Entry<V> {
	value: V,
	stored_at: Instant,
	weight: usize,
	last_used: u64,
}

impl<K: Hash + Eq + Clone, V> BoundedCache<K, V> {
	pub(crate) fn new(budget: usize, ttl: Duration, weigh: fn(&K, &V) -> usize) -> Self {
		Self {
			budget,
			ttl,
			weigh,
			entries: HashMap::new(),
			held: 0,
			uses: 0,
		}
	}

	/// The age and value stored for `key`; past `ttl` it is dropped and reads as a miss.
	pub(crate) fn get(&mut self, key: &K) -> Option<(Duration, &V)> {
		let age = self.entries.get(key)?.stored_at.elapsed();
		if age > self.ttl {
			self.remove(key);
			return None;
		}
		self.uses += 1;
		let entry = self.entries.get_mut(key)?;
		entry.last_used = self.uses;
		Some((age, &entry.value))
	}

	/// Store `value`, then drop what expired and, while over budget, the least recently used. A
	/// value over the whole budget is not stored: it would evict everything else.
	pub(crate) fn insert(&mut self, key: K, value: V) {
		self.remove(&key);
		self.drop_expired();
		let weight = (self.weigh)(&key, &value);
		if weight > self.budget {
			warn!("Not caching a {weight}-byte entry: over the cache's whole budget of {} bytes", self.budget);
			return;
		}
		self.uses += 1;
		self.held += weight;
		self.entries.insert(
			key,
			Entry {
				value,
				stored_at: Instant::now(),
				weight,
				last_used: self.uses,
			},
		);
		self.evict_to_budget();
	}

	pub(crate) fn clear(&mut self) {
		self.entries.clear();
		self.held = 0;
	}

	pub(crate) fn remove(&mut self, key: &K) {
		if let Some(entry) = self.entries.remove(key) {
			self.held -= entry.weight;
		}
	}

	/// Expiry on read alone never frees an entry nobody asks for again, which is most of them.
	fn drop_expired(&mut self) {
		let (ttl, held) = (self.ttl, &mut self.held);
		self.entries.retain(|_, entry| {
			let keep = entry.stored_at.elapsed() <= ttl;
			if !keep {
				*held -= entry.weight;
			}
			keep
		});
	}

	/// Scans for the oldest use each time: the caches hold at most a few hundred entries.
	fn evict_to_budget(&mut self) {
		while self.held > self.budget {
			let Some(oldest) = self.entries.iter().min_by_key(|(_, entry)| entry.last_used).map(|(key, _)| key.clone()) else {
				return;
			};
			self.remove(&oldest);
			debug!("Cache over budget: evicted one entry, {} bytes in {} entries left", self.held, self.entries.len());
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	const TTL: Duration = Duration::from_secs(300);

	/// Budget 10; an entry weighs its value.
	fn cache() -> BoundedCache<&'static str, usize> {
		BoundedCache::new(10, TTL, |_, value| *value)
	}

	fn has(cache: &BoundedCache<&'static str, usize>, key: &str) -> bool {
		cache.entries.contains_key(key)
	}

	#[test]
	fn over_budget_evicts_the_least_recently_used() {
		let mut cache = cache();
		cache.insert("a", 4);
		cache.insert("b", 4);
		assert_eq!(cache.get(&"a").map(|(_, value)| *value), Some(4));
		cache.insert("c", 4);
		assert_eq!((has(&cache, "a"), has(&cache, "b"), has(&cache, "c")), (true, false, true));
		assert_eq!(cache.held, 8);
	}

	#[test]
	fn a_heavy_entry_evicts_as_many_as_it_needs() {
		let mut cache = cache();
		for key in ["a", "b", "c", "d", "e"] {
			cache.insert(key, 2);
		}
		cache.insert("heavy", 7);
		assert_eq!((cache.held, cache.entries.len()), (9, 2), "the newest small one still fits");
		assert!(has(&cache, "e"));
	}

	#[test]
	fn replacing_and_removing_keep_the_count_exact() {
		let mut cache = cache();
		cache.insert("a", 4);
		cache.insert("a", 6);
		assert_eq!(cache.held, 6);
		cache.remove(&"a");
		cache.remove(&"a");
		assert_eq!((cache.held, cache.entries.len()), (0, 0));
	}

	#[test]
	fn a_value_over_the_whole_budget_is_not_stored_and_drops_its_old_copy() {
		let mut cache = cache();
		cache.insert("a", 4);
		cache.insert("b", 4);
		cache.insert("a", 11);
		assert_eq!((has(&cache, "a"), has(&cache, "b"), cache.held), (false, true, 4));
	}

	#[tokio::test(start_paused = true)]
	async fn an_insert_frees_expired_entries_nobody_asked_for_again() {
		let mut cache = cache();
		cache.insert("old", 1);
		tokio::time::advance(TTL).await;
		cache.insert("edge", 1);
		assert!(has(&cache, "old"), "ttl itself is still good");
		tokio::time::advance(Duration::from_secs(1)).await;
		cache.insert("new", 1);
		assert_eq!((has(&cache, "old"), has(&cache, "edge"), cache.held), (false, true, 2));
	}

	#[tokio::test(start_paused = true)]
	async fn an_expired_entry_reads_as_a_miss() {
		let mut cache = cache();
		cache.insert("a", 1);
		tokio::time::advance(TTL + Duration::from_secs(1)).await;
		assert!(cache.get(&"a").is_none());
		assert_eq!(cache.held, 0);
	}
}
