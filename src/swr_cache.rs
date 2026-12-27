use crate::upstream_log;
use cached::{Cached, SizedCache};
use log::{debug, warn};
use std::collections::HashMap;
use std::fmt::Debug;
use std::future::Future;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch::{self, error::SendError};
use tokio::time::Instant;

/// Stale-while-revalidate cache with one fetch per key at a time. A hit younger than `fresh` is
/// served as-is; one older than that (up to `stale_max`) is served immediately while a background
/// fetch replaces it, so a revisit within the window never waits. A miss waits for the key's fetch,
/// starting it only when none is in flight: the prefetcher's warm and the click that follows it
/// ask Reddit once. Only Ok results are cached; values are cloned on hit. The fetch function is the
/// test seam: `client::cached_json()` passes the source router (`sources`) and `client::gql()`
/// passes `fetch_gql` (live Reddit), the offline tests pass a fake. Ages use tokio's clock so tests
/// can pause and advance it.
pub(crate) struct SwrCache<K, V> {
	fresh: Duration,
	stale_max: Duration,
	entries: Mutex<SizedCache<K, (Instant, V)>>,
	/// The fetch in flight for each key. `invalidate` drops the key, so a fetch started before the
	/// eviction finds its generation gone and is not cached. Lock order: `flights`, then `entries`.
	flights: Mutex<HashMap<K, Flight<V>>>,
	next_generation: AtomicU64,
}

/// What a fetch ends in; None until it does.
type Landing<V> = Option<Result<V, String>>;

struct Flight<V> {
	generation: u64,
	landing: watch::Receiver<Landing<V>>,
}

impl<V> Flight<V> {
	/// Whether the fetch can still land. A fetch that panicked dropped its sender without removing
	/// its flight; the next `get` must start a new one, not wait on it.
	fn is_live(&self) -> bool {
		self.landing.has_changed().is_ok()
	}
}

impl<K, V> SwrCache<K, V>
where
	K: Hash + Eq + Clone + Debug + Send + 'static,
	V: Clone + Send + Sync + 'static,
{
	pub(crate) fn new(size: usize, fresh: Duration, stale_max: Duration) -> Self {
		Self {
			fresh,
			stale_max,
			entries: Mutex::new(SizedCache::with_size(size)),
			flights: Mutex::new(HashMap::new()),
			next_generation: AtomicU64::new(0),
		}
	}

	/// Drop `key` so the next `get` fetches. For a value that parsed but proved wrong for its caller
	/// (`client::distrust_listing`); otherwise the bad value keeps being served until `stale_max`.
	/// Also disowns an in-flight fetch of `key`: it was likely sent with the same bad token, and
	/// writing its result back would undo the eviction. Callers already waiting on it still get it.
	pub(crate) fn invalidate(&self, key: &K) {
		let mut flights = self.flights.lock().unwrap();
		flights.remove(key);
		self.entries.lock().unwrap().cache_remove(key);
	}

	/// `&'static self` because the fetch runs in its own task and outlives the call: a reader who
	/// clicks aborts the prefetch, and the click is waiting on the fetch that prefetch started.
	pub(crate) async fn get<F, Fut>(&'static self, key: K, fetch: F) -> Result<V, String>
	where
		F: FnOnce(K) -> Fut + Send + 'static,
		Fut: Future<Output = Result<V, String>> + Send + 'static,
	{
		let mut landing = {
			// Held across the lookup, so a fetch cannot land between the miss and the join.
			let mut flights = self.flights.lock().unwrap();
			let in_flight = flights.get(&key).filter(|flight| flight.is_live()).map(|flight| flight.landing.clone());
			match (self.lookup(&key), in_flight) {
				(Some((age, value)), in_flight) => {
					if age > self.fresh && in_flight.is_none() {
						debug!("Serving stale entry ({}s old) and refreshing: {key:?}", age.as_secs());
						self.launch(&mut flights, key.clone(), fetch(key));
					}
					return Ok(value);
				}
				(None, Some(landing)) => {
					debug!("Joining the fetch in flight: {key:?}");
					landing
				}
				(None, None) => self.launch(&mut flights, key.clone(), upstream_log::inherit(fetch(key))),
			}
		};
		let landed = match landing.wait_for(Option::is_some).await {
			Ok(landed) => landed.clone(),
			Err(_) => None,
		};
		landed.unwrap_or_else(|| Err("The request to Reddit did not finish".to_string()))
	}

	/// The age and value cached for `key`; past `stale_max` it is dropped and reads as a miss.
	fn lookup(&self, key: &K) -> Option<(Duration, V)> {
		let mut entries = self.entries.lock().unwrap();
		let hit = entries.cache_get(key).map(|(fetched_at, value)| (fetched_at.elapsed(), value.clone()));
		if hit.as_ref().is_some_and(|(age, _)| *age > self.stale_max) {
			entries.cache_remove(key);
			return None;
		}
		hit
	}

	/// Run `fetch` in its own task as `key`'s flight; returns where it lands.
	fn launch<Fut>(&'static self, flights: &mut HashMap<K, Flight<V>>, key: K, fetch: Fut) -> watch::Receiver<Landing<V>>
	where
		Fut: Future<Output = Result<V, String>> + Send + 'static,
	{
		let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
		let (land, landing) = watch::channel(None);
		flights.insert(
			key.clone(),
			Flight {
				generation,
				landing: landing.clone(),
			},
		);
		tokio::spawn(async move {
			let result = fetch.await;
			self.settle(&key, generation, &result);
			// With nobody waiting (a refresh, or every waiter gone) an error would be silent. The stale
			// copy keeps being served; it ages out at stale_max on its own.
			if let Err(SendError(Some(Err(e)))) = land.send(Some(result)) {
				warn!("Background fetch failed for {key:?}: {e}");
			}
		});
		landing
	}

	/// End `key`'s flight and cache what it fetched, unless `invalidate` disowned it meanwhile.
	fn settle(&self, key: &K, generation: u64, result: &Result<V, String>) {
		let mut flights = self.flights.lock().unwrap();
		if flights.get(key).is_none_or(|flight| flight.generation != generation) {
			debug!("Not caching a fetch of {key:?} that was invalidated while in flight");
			return;
		}
		flights.remove(key);
		if let Ok(value) = result {
			self.entries.lock().unwrap().cache_set(key.clone(), (Instant::now(), value.clone()));
		}
	}
}

#[cfg(test)]
mod tests {
	// Offline: the SWR cache driven by a fake fetch on a paused clock (AGENTS.md "Test seams").

	use super::*;
	use futures_lite::{future::Boxed, FutureExt};
	use std::sync::atomic::{AtomicUsize, Ordering};
	use std::sync::Arc;
	use tokio::sync::Notify;

	const FRESH: Duration = Duration::from_secs(30);
	const STALE_MAX: Duration = Duration::from_secs(300);

	/// The cache's refresh task needs `&'static`; each test gets its own, leaked for the process.
	fn cache() -> &'static SwrCache<&'static str, usize> {
		Box::leak(Box::new(SwrCache::new(10, FRESH, STALE_MAX)))
	}

	/// A fetch that returns how many times it has been called (1, 2, ...).
	fn counting(calls: &Arc<AtomicUsize>) -> impl FnOnce(&'static str) -> Boxed<Result<usize, String>> {
		let calls = calls.clone();
		move |_| async move { Ok(calls.fetch_add(1, Ordering::SeqCst) + 1) }.boxed()
	}

	fn failing(calls: &Arc<AtomicUsize>) -> impl FnOnce(&'static str) -> Boxed<Result<usize, String>> {
		let calls = calls.clone();
		move |_| {
			async move {
				calls.fetch_add(1, Ordering::SeqCst);
				Err("upstream down".to_string())
			}
			.boxed()
		}
	}

	/// Let spawned refresh tasks run to completion: with the clock paused, a sleep only returns
	/// once every other task is idle.
	async fn settle() {
		tokio::time::sleep(Duration::from_millis(1)).await;
	}

	#[tokio::test(start_paused = true)]
	async fn swr_refresh_in_flight_at_invalidate_does_not_write_back() {
		let cache = cache();
		cache.get("k", |_| async { Ok(1) }.boxed()).await.unwrap();
		tokio::time::advance(FRESH + Duration::from_secs(1)).await;

		// A stale hit starts a refresh that is still fetching (with the bad token) when the caller
		// invalidates; when it finishes, its value must not reappear.
		let release = Arc::new(Notify::new());
		let gate = release.clone();
		assert_eq!(
			cache
				.get("k", move |_| async move {
					gate.notified().await;
					Ok(99)
				}
				.boxed())
				.await,
			Ok(1)
		);
		settle().await;
		cache.invalidate(&"k");
		release.notify_one();
		settle().await;

		assert_eq!(cache.get("k", |_| async { Ok(2) }.boxed()).await, Ok(2), "the in-flight 99 was discarded");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_invalidated_entry_is_fetched_again_even_when_fresh() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(1));
		cache.invalidate(&"k");
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2), "no stale copy survives invalidate");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_fresh_hit_skips_the_fetch() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(1));
		tokio::time::advance(FRESH - Duration::from_secs(1)).await;
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(1));
		settle().await;
		assert_eq!(calls.load(Ordering::SeqCst), 1);
	}

	#[tokio::test(start_paused = true)]
	async fn swr_stale_hit_serves_stale_then_refreshes() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		cache.get("k", counting(&calls)).await.unwrap();
		tokio::time::advance(FRESH + Duration::from_secs(1)).await;

		assert_eq!(cache.get("k", counting(&calls)).await, Ok(1), "stale value served without waiting");
		settle().await;
		assert_eq!(calls.load(Ordering::SeqCst), 2, "one background refresh");
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2), "refreshed value replaces the stale one");
		settle().await;
		assert_eq!(calls.load(Ordering::SeqCst), 2, "the refreshed entry is fresh again");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_concurrent_stale_hits_refresh_once() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		cache.get("k", counting(&calls)).await.unwrap();
		tokio::time::advance(FRESH + Duration::from_secs(1)).await;

		// The refresh parks on a gate so every hit below lands while it is in flight.
		let gate = Arc::new(Notify::new());
		for _ in 0..5 {
			let (gate, calls) = (gate.clone(), calls.clone());
			let held = move |_| {
				async move {
					gate.notified().await;
					Ok(calls.fetch_add(1, Ordering::SeqCst) + 1)
				}
				.boxed()
			};
			assert_eq!(cache.get("k", held).await, Ok(1));
		}
		gate.notify_one();
		settle().await;
		// A second refresh would still be parked on the gate, uncounted; this catches it.
		assert_eq!(cache.flights.lock().unwrap().len(), 0, "no refresh left in flight");
		assert_eq!(calls.load(Ordering::SeqCst), 2, "five stale hits, one refresh");
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2));
	}

	#[tokio::test(start_paused = true)]
	async fn swr_failed_refresh_keeps_the_stale_copy_and_retries() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		cache.get("k", counting(&calls)).await.unwrap();
		tokio::time::advance(FRESH + Duration::from_secs(1)).await;

		assert_eq!(cache.get("k", failing(&calls)).await, Ok(1));
		settle().await;
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(1), "still the stale copy");
		settle().await;
		assert_eq!(calls.load(Ordering::SeqCst), 3, "the failed refresh released its slot, so the next stale hit refreshed");
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(3));
	}

	#[tokio::test(start_paused = true)]
	async fn swr_expired_entry_is_a_miss() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		cache.get("k", counting(&calls)).await.unwrap();
		tokio::time::advance(STALE_MAX + Duration::from_secs(1)).await;
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2), "past stale_max the caller waits for a fresh fetch");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_errors_are_not_cached() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		assert_eq!(cache.get("k", failing(&calls)).await, Err("upstream down".to_string()));
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2));
	}

	/// A fetch that counts itself when it starts, then waits for `gate`.
	fn gated(calls: &Arc<AtomicUsize>, gate: &Arc<Notify>) -> impl FnOnce(&'static str) -> Boxed<Result<usize, String>> {
		let (calls, gate) = (calls.clone(), gate.clone());
		move |_| {
			async move {
				let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
				gate.notified().await;
				Ok(call)
			}
			.boxed()
		}
	}

	#[tokio::test(start_paused = true)]
	async fn swr_concurrent_misses_share_one_fetch() {
		let (cache, calls, gate) = (cache(), Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
		let (prefetch, click, ()) = tokio::join!(cache.get("k", gated(&calls, &gate)), cache.get("k", gated(&calls, &gate)), async {
			settle().await;
			gate.notify_waiters();
		});
		assert_eq!((prefetch, click), (Ok(1), Ok(1)));
		assert_eq!(calls.load(Ordering::SeqCst), 1);
	}

	#[tokio::test(start_paused = true)]
	async fn swr_an_aborted_caller_does_not_cancel_the_fetch_others_wait_on() {
		let (cache, calls, gate) = (cache(), Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
		let prefetch = tokio::spawn(cache.get("k", gated(&calls, &gate)));
		settle().await;
		prefetch.abort();
		settle().await;
		let (click, ()) = tokio::join!(cache.get("k", gated(&calls, &gate)), async {
			settle().await;
			gate.notify_waiters();
		});
		assert_eq!(click, Ok(1), "the click got the aborted prefetch's fetch");
		assert_eq!(calls.load(Ordering::SeqCst), 1);
	}

	#[tokio::test(start_paused = true)]
	async fn swr_concurrent_misses_share_an_error_and_the_next_get_retries() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		let (a, b) = tokio::join!(cache.get("k", failing(&calls)), cache.get("k", failing(&calls)));
		assert_eq!((a, b), (Err("upstream down".to_string()), Err("upstream down".to_string())));
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2), "one failed fetch, then a new one");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_a_miss_in_flight_at_invalidate_is_not_cached() {
		let (cache, calls, gate) = (cache(), Arc::new(AtomicUsize::new(0)), Arc::new(Notify::new()));
		let (waiting, ()) = tokio::join!(cache.get("k", gated(&calls, &gate)), async {
			settle().await;
			cache.invalidate(&"k");
			gate.notify_waiters();
		});
		assert_eq!(waiting, Ok(1), "the caller already waiting still gets its answer");
		assert_eq!(cache.get("k", counting(&calls)).await, Ok(2), "but it was not cached");
	}

	#[tokio::test(start_paused = true)]
	async fn swr_a_panicked_fetch_fails_its_callers_and_does_not_block_the_key() {
		let cache = cache();
		let panics = |_| async { panic!("fetch panicked (expected by this test)") }.boxed();
		assert_eq!(cache.get("k", panics).await, Err("The request to Reddit did not finish".to_string()));
		assert_eq!(cache.get("k", |_| async { Ok(7) }.boxed()).await, Ok(7));
	}

	#[tokio::test(start_paused = true)]
	async fn swr_a_miss_keeps_its_cause_and_a_refresh_is_background() {
		use crate::upstream_log::{current_cause, scope, Cause};
		let cache: &'static SwrCache<&'static str, &'static str> = Box::leak(Box::new(SwrCache::new(10, FRESH, STALE_MAX)));
		let cause = |_| async { Ok(current_cause()) }.boxed();
		assert_eq!(scope(Cause::Page, cache.get("k", cause)).await, Ok("page"));
		tokio::time::advance(FRESH + Duration::from_secs(1)).await;
		scope(Cause::Page, cache.get("k", cause)).await.unwrap();
		settle().await;
		assert_eq!(cache.get("k", cause).await, Ok("background"));
	}

	#[tokio::test(start_paused = true)]
	async fn swr_keys_are_independent() {
		let (cache, calls) = (cache(), Arc::new(AtomicUsize::new(0)));
		assert_eq!(cache.get("a", counting(&calls)).await, Ok(1));
		assert_eq!(cache.get("b", counting(&calls)).await, Ok(2));
		assert_eq!(cache.get("a", counting(&calls)).await, Ok(1));
	}
}
