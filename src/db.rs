use log::{error, info};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

/// How long a visit is remembered.
const VISIT_WINDOW_SECS: i64 = 30 * 24 * 60 * 60;
/// Opens of a thread closer together than this are one visit, so a refresh keeps its "new" marks.
const SAME_VISIT_SECS: i64 = 30 * 60;

// Idempotent by construction (IF NOT EXISTS): it runs on every open, so a new table or index is
// added here and existing databases pick it up at the next start. A column change to an existing
// table needs a real migration step, which this file does not have yet.
// Databases older than 0.46.0 also hold `reading_history`, which nothing reads or writes: it counted
// prefetched pages as visits, so `thread_visits` starts over.
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS thread_visits (
		post_id TEXT PRIMARY KEY,
		seen_at INTEGER NOT NULL,
		since INTEGER,
		comments INTEGER NOT NULL
	) WITHOUT ROWID;
	CREATE TABLE IF NOT EXISTS saved_items (
		post_id TEXT PRIMARY KEY,
		title TEXT NOT NULL,
		subreddit TEXT NOT NULL,
		url TEXT NOT NULL,
		saved_at INTEGER NOT NULL
	);
	CREATE INDEX IF NOT EXISTS idx_visits_seen_at ON thread_visits(seen_at);
	CREATE INDEX IF NOT EXISTS idx_saved_subreddit ON saved_items(subreddit);
	CREATE TABLE IF NOT EXISTS app_install (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		device_id TEXT NOT NULL,
		version TEXT NOT NULL,
		build INTEGER NOT NULL,
		android INTEGER NOT NULL,
		down_rate TEXT NOT NULL,
		model TEXT NOT NULL,
		ad_id TEXT NOT NULL,
		p_device_id TEXT NOT NULL,
		loid TEXT NOT NULL
	);";

// The process-wide store. Panics at first use if the directory behind REDLIB_DB_PATH is missing
// or unwritable (docs/fork.md "Building on the Mac"); `main` forces it at startup via `init()`.
static DB: LazyLock<Mutex<Store>> = LazyLock::new(|| {
	let path = std::env::var("REDLIB_DB_PATH").unwrap_or_else(|_| "/data/redlib.db".to_string());
	let store = Store::open(&path).unwrap_or_else(|e| panic!("Failed to open SQLite database at {path}: {e}"));
	info!("SQLite database initialized at {path}");
	Mutex::new(store)
});

/// Initialize the database. Call once at startup to ensure tables exist.
pub fn init() {
	LazyLock::force(&DB);
}

/// Record that the reader opened a thread showing `comments` comments, off the request path: the
/// commit waits for the disk, and the page does not depend on it (`new_since`).
pub fn record_visit(post_id: String, comments: i64) {
	tokio::task::spawn_blocking(move || {
		if let Err(e) = DB.lock().unwrap().record_visit(&post_id, comments, now()) {
			error!("Failed to record visit for {post_id}: {e}");
		}
	});
}

/// When the reader's previous visit to a thread was: comments posted later are new to them. None
/// on a first visit.
pub fn new_since(post_id: &str) -> Option<i64> {
	DB.lock().unwrap().new_since(post_id, now()).unwrap_or_else(|e| {
		error!("Failed to read the last visit to {post_id}: {e}");
		None
	})
}

/// The visited threads among `post_ids`, each with its comment count at the last visit.
pub fn visited(post_ids: &[&str]) -> HashMap<String, i64> {
	DB.lock().unwrap().visited(post_ids).unwrap_or_else(|e| {
		error!("Failed to read thread visits: {e}");
		HashMap::new()
	})
}

/// Save a post/thread.
pub fn save_item(post_id: &str, title: &str, subreddit: &str, url: &str) {
	if let Err(e) = DB.lock().unwrap().save_item(post_id, title, subreddit, url, now()) {
		error!("Failed to save item {post_id}: {e}");
	}
}

/// Remove a saved item.
pub fn unsave_item(post_id: &str) {
	if let Err(e) = DB.lock().unwrap().unsave_item(post_id) {
		error!("Failed to unsave item {post_id}: {e}");
	}
}

/// Check if a post is saved.
pub fn is_saved(post_id: &str) -> bool {
	DB.lock().unwrap().is_saved(post_id)
}

/// Ids of every saved post and comment, for marking a thread's comments in one query.
pub fn saved_ids() -> HashSet<String> {
	DB.lock().unwrap().saved_ids().unwrap_or_else(|e| {
		error!("Failed to read saved ids: {e}");
		HashSet::new()
	})
}

/// A saved item returned from the database.
pub struct SavedItem {
	pub post_id: String,
	pub title: String,
	pub subreddit: String,
	pub url: String,
	pub saved_at: String,
}

/// A group of saved items by subreddit.
pub struct SavedGroup {
	pub subreddit: String,
	pub items: Vec<SavedItem>,
}

/// Get all saved items, grouped by subreddit.
pub fn saved_items_grouped() -> Vec<SavedGroup> {
	DB.lock().unwrap().saved_items_grouped(now()).unwrap_or_else(|e| {
		error!("Failed to read saved items: {e}");
		Vec::new()
	})
}

/// The one Android-app install redlib presents as, as stored: a single row (`id = 1`). Mapped to
/// and from `app_install::Install`, which owns its rules (release upgrades, phone choice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInstallRow {
	pub device_id: String,
	pub version: String,
	pub build: i64,
	pub android: i64,
	pub down_rate: String,
	pub model: String,
	pub ad_id: String,
	pub p_device_id: String,
	pub loid: String,
}

/// The stored install, or None when there is none yet (or it cannot be read, which is logged).
pub fn load_app_install() -> Option<AppInstallRow> {
	DB.lock().unwrap().load_app_install().unwrap_or_else(|e| {
		error!("Failed to read the app install: {e}");
		None
	})
}

/// Store `row` as the install, replacing any previous one.
pub fn save_app_install(row: &AppInstallRow) {
	if let Err(e) = DB.lock().unwrap().save_app_install(row) {
		error!("Failed to save the app install: {e}");
	}
}

/// One SQLite connection and every query against it. Times are explicit unix seconds so the
/// tests can place rows in the past; the free functions above pass `now()`.
struct Store {
	conn: Connection,
}

impl Store {
	fn open(path: &str) -> rusqlite::Result<Self> {
		Self::with_schema(Connection::open(path)?)
	}

	fn with_schema(conn: Connection) -> rusqlite::Result<Self> {
		// Enable WAL mode for better concurrent read performance
		conn.execute_batch("PRAGMA journal_mode=WAL;")?;
		conn.execute_batch(SCHEMA)?;
		Ok(Self { conn })
	}

	/// A visit later than `SAME_VISIT_SECS` after the last one makes that last one the baseline for
	/// "new"; a sooner one keeps the baseline. One transaction with the cleanup, so one commit.
	fn record_visit(&self, post_id: &str, comments: i64, at: i64) -> rusqlite::Result<()> {
		let tx = self.conn.unchecked_transaction()?;
		tx.execute(
			"INSERT INTO thread_visits (post_id, seen_at, since, comments) VALUES (?1, ?2, NULL, ?3)
			 ON CONFLICT(post_id) DO UPDATE SET
				since = CASE WHEN ?2 - seen_at >= ?4 THEN seen_at ELSE since END, seen_at = ?2, comments = ?3",
			params![post_id, at, comments, SAME_VISIT_SECS],
		)?;
		tx.execute("DELETE FROM thread_visits WHERE seen_at < ?1", params![at - VISIT_WINDOW_SECS])?;
		tx.commit()
	}

	/// The baseline `record_visit` stores for a visit at `now`, whether or not it has run yet.
	fn new_since(&self, post_id: &str, now: i64) -> rusqlite::Result<Option<i64>> {
		self
			.conn
			.prepare_cached("SELECT CASE WHEN ?2 - seen_at >= ?3 THEN seen_at ELSE since END FROM thread_visits WHERE post_id = ?1")?
			.query_row(params![post_id, now, SAME_VISIT_SECS], |row| row.get(0))
			.optional()
			.map(Option::flatten)
	}

	/// One query for a whole listing: the ids travel as one JSON array.
	fn visited(&self, post_ids: &[&str]) -> rusqlite::Result<HashMap<String, i64>> {
		self
			.conn
			.prepare_cached("SELECT post_id, comments FROM thread_visits WHERE post_id IN (SELECT value FROM json_each(?1))")?
			.query_map([serde_json::json!(post_ids).to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?
			.collect()
	}

	/// Saving an already-saved post keeps its original `saved_at`.
	fn save_item(&self, post_id: &str, title: &str, subreddit: &str, url: &str, at: i64) -> rusqlite::Result<()> {
		self.conn.execute(
			"INSERT OR IGNORE INTO saved_items (post_id, title, subreddit, url, saved_at)
			 VALUES (?1, ?2, ?3, ?4, ?5)",
			params![post_id, title, subreddit, url, at],
		)?;
		Ok(())
	}

	fn unsave_item(&self, post_id: &str) -> rusqlite::Result<()> {
		self.conn.execute("DELETE FROM saved_items WHERE post_id = ?1", params![post_id])?;
		Ok(())
	}

	fn is_saved(&self, post_id: &str) -> bool {
		self.conn.query_row("SELECT 1 FROM saved_items WHERE post_id = ?1", params![post_id], |_| Ok(())).is_ok()
	}

	fn saved_ids(&self) -> rusqlite::Result<HashSet<String>> {
		self.conn.prepare_cached("SELECT post_id FROM saved_items")?.query_map([], |row| row.get(0))?.collect()
	}

	/// Groups ordered by subreddit, items within a group newest first.
	fn saved_items_grouped(&self, now: i64) -> rusqlite::Result<Vec<SavedGroup>> {
		let mut stmt = self
			.conn
			.prepare("SELECT post_id, title, subreddit, url, saved_at FROM saved_items ORDER BY subreddit, saved_at DESC")?;
		let items = stmt
			.query_map([], |row| {
				Ok(SavedItem {
					post_id: row.get(0)?,
					title: row.get(1)?,
					subreddit: row.get(2)?,
					url: row.get(3)?,
					saved_at: format_age(now - row.get::<_, i64>(4)?),
				})
			})?
			.filter_map(Result::ok);

		let mut groups: Vec<SavedGroup> = Vec::new();
		for item in items {
			if let Some(group) = groups.last_mut().filter(|g| g.subreddit == item.subreddit) {
				group.items.push(item);
			} else {
				groups.push(SavedGroup {
					subreddit: item.subreddit.clone(),
					items: vec![item],
				});
			}
		}
		Ok(groups)
	}

	fn load_app_install(&self) -> rusqlite::Result<Option<AppInstallRow>> {
		self
			.conn
			.query_row(
				"SELECT device_id, version, build, android, down_rate, model, ad_id, p_device_id, loid FROM app_install WHERE id = 1",
				[],
				|row| {
					Ok(AppInstallRow {
						device_id: row.get(0)?,
						version: row.get(1)?,
						build: row.get(2)?,
						android: row.get(3)?,
						down_rate: row.get(4)?,
						model: row.get(5)?,
						ad_id: row.get(6)?,
						p_device_id: row.get(7)?,
						loid: row.get(8)?,
					})
				},
			)
			.optional()
	}

	fn save_app_install(&self, row: &AppInstallRow) -> rusqlite::Result<()> {
		self.conn.execute(
			"INSERT OR REPLACE INTO app_install (id, device_id, version, build, android, down_rate, model, ad_id, p_device_id, loid)
			 VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
			params![
				row.device_id,
				row.version,
				row.build,
				row.android,
				row.down_rate,
				row.model,
				row.ad_id,
				row.p_device_id,
				row.loid
			],
		)?;
		Ok(())
	}
}

fn now() -> i64 {
	std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn format_age(seconds_ago: i64) -> String {
	if seconds_ago < 60 {
		"just now".to_string()
	} else if seconds_ago < 3600 {
		format!("{}m ago", seconds_ago / 60)
	} else if seconds_ago < 86400 {
		format!("{}h ago", seconds_ago / 3600)
	} else {
		format!("{}d ago", seconds_ago / 86400)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use std::path::PathBuf;

	const NOW: i64 = 1_800_000_000;
	const DAY: i64 = 24 * 60 * 60;

	fn memory() -> Store {
		Store::with_schema(Connection::open_in_memory().unwrap()).unwrap()
	}

	/// A database file in the system temp dir, removed (with its WAL sidecars) on drop.
	struct TempDb(PathBuf);

	impl TempDb {
		fn new(name: &str) -> Self {
			let path = std::env::temp_dir().join(format!("redlib-db-test-{}-{name}.db", std::process::id()));
			let db = Self(path);
			db.remove();
			db
		}

		fn path(&self) -> &str {
			self.0.to_str().unwrap()
		}

		fn remove(&self) {
			for suffix in ["", "-wal", "-shm"] {
				let _ = std::fs::remove_file(format!("{}{suffix}", self.path()));
			}
		}
	}

	impl Drop for TempDb {
		fn drop(&mut self) {
			self.remove();
		}
	}

	#[test]
	fn open_creates_the_schema_in_wal_mode() {
		let file = TempDb::new("schema");
		let store = Store::open(file.path()).unwrap();
		let mode: String = store.conn.query_row("PRAGMA journal_mode", [], |row| row.get(0)).unwrap();
		assert_eq!(mode, "wal");
		let tables: Vec<String> = store
			.conn
			.prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY name")
			.unwrap()
			.query_map([], |row| row.get(0))
			.unwrap()
			.map(Result::unwrap)
			.collect();
		assert_eq!(tables, ["app_install", "idx_saved_subreddit", "idx_visits_seen_at", "saved_items", "thread_visits"]);
	}

	#[test]
	fn reopening_an_existing_file_keeps_its_rows() {
		let file = TempDb::new("reopen");
		Store::open(file.path()).unwrap().save_item("p1", "Title", "rust", "/r/rust/comments/p1", NOW).unwrap();
		let reopened = Store::open(file.path()).unwrap();
		assert!(reopened.is_saved("p1"));
		Store::with_schema(reopened.conn).unwrap();
	}

	#[test]
	fn new_since_is_the_previous_visit_and_survives_a_refresh() {
		let store = memory();
		let (first, second) = (NOW - DAY, NOW);
		assert_eq!(store.new_since("p1", first).unwrap(), None);
		store.record_visit("p1", 10, first).unwrap();
		assert_eq!(store.new_since("p1", first + 60).unwrap(), None, "a refresh of the first visit marks nothing");

		assert_eq!(store.new_since("p1", second).unwrap(), Some(first), "before the visit is recorded");
		store.record_visit("p1", 15, second).unwrap();
		assert_eq!(store.new_since("p1", second).unwrap(), Some(first), "and after");
		store.record_visit("p1", 16, second + SAME_VISIT_SECS - 1).unwrap();
		assert_eq!(store.new_since("p1", second + SAME_VISIT_SECS).unwrap(), Some(first), "a refresh keeps the marks");
		assert_eq!(store.new_since("p1", second + 2 * SAME_VISIT_SECS).unwrap(), Some(second + SAME_VISIT_SECS - 1));
	}

	#[test]
	fn visited_finds_only_the_ids_asked_for_with_their_last_count() {
		let store = memory();
		store.record_visit("a", 1, NOW).unwrap();
		store.record_visit("a", 5, NOW + 1).unwrap();
		store.record_visit("b", 2, NOW).unwrap();
		assert_eq!(store.visited(&["a", "c", "x\"]'"]).unwrap(), HashMap::from([("a".to_string(), 5)]));
		assert!(store.visited(&[]).unwrap().is_empty());
	}

	#[test]
	fn record_visit_forgets_visits_older_than_the_window() {
		let store = memory();
		store.record_visit("old", 1, NOW - VISIT_WINDOW_SECS - 1).unwrap();
		store.record_visit("kept", 1, NOW - VISIT_WINDOW_SECS + 1).unwrap();
		store.record_visit("now", 1, NOW).unwrap();
		let mut left: Vec<String> = store.visited(&["old", "kept", "now"]).unwrap().into_keys().collect();
		left.sort();
		assert_eq!(left, ["kept", "now"]);
	}

	#[test]
	fn save_unsave_round_trip() {
		let store = memory();
		assert!(!store.is_saved("p1"));
		store.save_item("p1", "Title", "rust", "/r/rust/comments/p1", NOW).unwrap();
		assert!(store.is_saved("p1"));
		assert_eq!(store.saved_ids().unwrap(), HashSet::from(["p1".to_string()]));
		store.unsave_item("p1").unwrap();
		assert!(!store.is_saved("p1"));
		store.unsave_item("p1").unwrap();
	}

	#[test]
	fn saving_twice_keeps_the_first_saved_at() {
		let store = memory();
		store.save_item("p1", "Title", "rust", "/u", NOW - 2 * DAY).unwrap();
		store.save_item("p1", "Title", "rust", "/u", NOW).unwrap();
		let groups = store.saved_items_grouped(NOW).unwrap();
		assert_eq!(groups[0].items[0].saved_at, "2d ago");
	}

	#[test]
	fn saved_items_group_by_subreddit_newest_first() {
		let store = memory();
		store.save_item("a1", "A old", "askscience", "/a1", NOW - 3 * 3600).unwrap();
		store.save_item("r1", "R", "rust", "/r1", NOW - 30).unwrap();
		store.save_item("a2", "A new", "askscience", "/a2", NOW - 5 * 60).unwrap();

		let groups = store.saved_items_grouped(NOW).unwrap();
		let shape: Vec<(&str, Vec<(&str, &str)>)> = groups
			.iter()
			.map(|g| (g.subreddit.as_str(), g.items.iter().map(|i| (i.post_id.as_str(), i.saved_at.as_str())).collect()))
			.collect();
		assert_eq!(shape, [("askscience", vec![("a2", "5m ago"), ("a1", "3h ago")]), ("rust", vec![("r1", "just now")])]);
		assert_eq!((groups[1].items[0].title.as_str(), groups[1].items[0].url.as_str()), ("R", "/r1"));
	}

	fn install_row(device_id: &str, loid: &str) -> AppInstallRow {
		AppInstallRow {
			device_id: device_id.to_string(),
			version: "2026.44.0".to_string(),
			build: 2_644_001,
			android: 15,
			down_rate: "42.125".to_string(),
			model: "Pixel 8".to_string(),
			ad_id: "ad".to_string(),
			p_device_id: "pd".to_string(),
			loid: loid.to_string(),
		}
	}

	#[test]
	fn app_install_round_trips_as_one_row() {
		let store = memory();
		assert_eq!(store.load_app_install().unwrap(), None);
		store.save_app_install(&install_row("dev-1", "")).unwrap();
		assert_eq!(store.load_app_install().unwrap(), Some(install_row("dev-1", "")));

		// A renewal saves the loid Reddit returned; a block saves a new device. Either replaces the row.
		store.save_app_install(&install_row("dev-1", "loid-1")).unwrap();
		store.save_app_install(&install_row("dev-2", "")).unwrap();
		assert_eq!(store.load_app_install().unwrap(), Some(install_row("dev-2", "")));
		let count: i64 = store.conn.query_row("SELECT COUNT(*) FROM app_install", [], |row| row.get(0)).unwrap();
		assert_eq!(count, 1);
	}

	#[test]
	fn app_install_survives_a_reopen() {
		let file = TempDb::new("install");
		Store::open(file.path()).unwrap().save_app_install(&install_row("dev-1", "loid-1")).unwrap();
		assert_eq!(Store::open(file.path()).unwrap().load_app_install().unwrap(), Some(install_row("dev-1", "loid-1")));
	}

	#[test]
	fn format_age_boundaries() {
		assert_eq!(format_age(59), "just now");
		assert_eq!(format_age(60), "1m ago");
		assert_eq!(format_age(3599), "59m ago");
		assert_eq!(format_age(3600), "1h ago");
		assert_eq!(format_age(86_399), "23h ago");
		assert_eq!(format_age(86_400), "1d ago");
	}
}
