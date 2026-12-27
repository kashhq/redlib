//! One thread page's Reddit data: the post from `/by_id/` and its comments from the Android
//! GraphQL query (`gql_comments`), since Reddit 403s the thread JSON routes for app-only tokens.
//! Used by `post::item`.

use crate::client::{distrust_listing, gql};
use crate::gql_comments::{is_supported_sort, listing, request_body, CommentsRequest};
use crate::sources::json;
use log::{debug, warn};
use serde_json::Value;
use std::future::Future;
use std::time::Instant;

/// What `post::item` asked for, from its route and query.
pub struct ThreadQuery {
	pub post_id: String,
	pub comment_id: Option<String>,
	/// The `sort` query parameter, else the `comment_sort` setting. None defers to the post's
	/// `suggested_sort`, which costs a second comments request when the post has one.
	pub sort: Option<String>,
	/// The base64 cursor of a "more" link.
	pub cursor: Option<String>,
	pub context: usize,
	pub quarantine: bool,
}

pub struct Thread {
	/// The `/by_id/` listing's child, as `model::parse_post` reads it.
	pub post: Value,
	/// The comments Listing (`gql_comments::listing`); None when Reddit did not return them, and
	/// the page renders the post alone.
	pub comments: Option<Value>,
	/// The sort the comments were served in (Reddit's applied sort when they came back).
	pub sort: String,
}

/// The post and its comments, in one round trip unless the post suggests another sort. Only the
/// post's errors fail the page (including "quarantined" and "gated", which `post::item` turns into
/// the opt-in page); a comments failure is logged and yields `comments: None`.
pub async fn fetch(query: ThreadQuery) -> Result<Thread, String> {
	let asked = query.sort.clone().filter(|sort| !sort.is_empty());
	assemble(asked, post(&query), |sort| comments(&query, sort)).await
}

/// `fetch` over its two reads (the tests pass fakes). With no sort asked for, the comments are
/// fetched beside the post in Reddit's default sort, and again only when the post turns out to
/// suggest another one: 6 of 168 listed posts did (2026-12-26), and waiting for the post to find out cost every such
/// thread a second round trip.
async fn assemble<Fut>(asked: Option<String>, post: impl Future<Output = Result<Value, String>>, comments: impl Fn(String) -> Fut) -> Result<Thread, String>
where
	Fut: Future<Output = Option<Value>>,
{
	let first = asked.clone().unwrap_or_else(|| DEFAULT_SORT.to_string());
	let (post, found) = tokio::join!(post, comments(first.clone()));
	let post = post?;
	let suggested = post["data"]["suggested_sort"].as_str().filter(|sort| asked.is_none() && differs_from_default(sort));
	let (sort, comments) = match suggested {
		Some(suggested) => (suggested.to_string(), comments(suggested.to_string()).await),
		None => (first, found),
	};
	let sort = comments.as_ref().and_then(|listing| listing["data"]["sort"].as_str()).map_or(sort, str::to_string);
	Ok(Thread { post, comments, sort })
}

/// Reddit's sort for a post that suggests none; `best` is its other name.
const DEFAULT_SORT: &str = "confidence";

fn differs_from_default(sort: &str) -> bool {
	is_supported_sort(sort) && sort != DEFAULT_SORT && sort != "best"
}

/// The post alone, from `/by_id/` (PostsByIds through `sources`, REST as its fallback).
async fn post(query: &ThreadQuery) -> Result<Value, String> {
	let path = format!("/by_id/t3_{}.json?raw_json=1", query.post_id);
	let listing = json(path.clone(), query.quarantine).await?;
	match listing["data"]["children"].as_array() {
		// No `children` at all is the degraded-token answer, not a missing post.
		None => Err(distrust_listing(&path, query.quarantine, &listing).await),
		Some(children) => children.first().cloned().ok_or_else(|| "Post not found".to_string()),
	}
}

/// The comments Listing in `sort`, or None (logged) when the request cannot be built, Reddit
/// fails it, or the response does not convert.
async fn comments(query: &ThreadQuery, sort: String) -> Option<Value> {
	let started = Instant::now();
	let req = CommentsRequest {
		post_id: query.post_id.clone(),
		comment_id: query.comment_id.clone(),
		sort,
		cursor: query.cursor.clone(),
		context: query.context,
	};
	let result = async {
		let response = gql(request_body(&req)?).await?;
		listing(&response, &req)
	};
	match result.await {
		Ok(listing) => {
			debug!(
				"[thread] t3_{}: {} top-level comments, sort {}, {}ms",
				req.post_id,
				listing["data"]["children"].as_array().map_or(0, Vec::len),
				listing["data"]["sort"],
				started.elapsed().as_millis()
			);
			Some(listing)
		}
		Err(e) => {
			warn!("[thread] t3_{}: comments unavailable, rendering the post alone: {e}", req.post_id);
			None
		}
	}
}

#[cfg(test)]
mod tests {
	// Offline: `assemble` driven by a fake post and comments (AGENTS.md "Test seams").

	use super::*;
	use serde_json::json;
	use std::sync::Mutex;

	/// The thread's sort and the sorts its comments were requested in.
	async fn sorts(asked: Option<&str>, suggested: Option<&str>) -> (String, Vec<String>) {
		let requested = Mutex::new(Vec::new());
		let post = async { Ok(json!({ "data": { "suggested_sort": suggested } })) };
		let comments = |sort: String| {
			requested.lock().unwrap().push(sort.clone());
			async move { Some(json!({ "data": { "children": [], "sort": sort } })) }
		};
		let thread = assemble(asked.map(str::to_string), post, comments).await.unwrap();
		assert_eq!(thread.comments.unwrap()["data"]["sort"], thread.sort.as_str(), "the comments shown are in the sort named");
		(thread.sort, requested.into_inner().unwrap())
	}

	#[tokio::test]
	async fn comments_are_requested_once_unless_the_post_suggests_another_sort() {
		let one = |sort: &str| (sort.to_string(), vec![sort.to_string()]);
		assert_eq!(sorts(None, None).await, one("confidence"));
		assert_eq!(sorts(None, Some("confidence")).await, one("confidence"));
		assert_eq!(sorts(None, Some("best")).await, one("confidence"));
		assert_eq!(sorts(None, Some("live")).await, one("confidence"), "a sort GraphQL does not serve");
		assert_eq!(sorts(Some("new"), Some("qa")).await, one("new"), "the reader's sort wins");
		assert_eq!(sorts(None, Some("qa")).await, ("qa".to_string(), vec!["confidence".to_string(), "qa".to_string()]));
	}

	#[tokio::test(start_paused = true)]
	async fn the_post_and_its_comments_share_a_round_trip() {
		const TRIP: std::time::Duration = std::time::Duration::from_millis(400);
		let started = tokio::time::Instant::now();
		let post = async {
			tokio::time::sleep(TRIP).await;
			Ok(json!({ "data": {} }))
		};
		assemble(None, post, |_| async {
			tokio::time::sleep(TRIP).await;
			None
		})
		.await
		.unwrap();
		assert_eq!(started.elapsed().as_millis(), TRIP.as_millis());
	}

	#[tokio::test]
	async fn a_failed_post_fails_the_thread_and_failed_comments_do_not() {
		let failed = assemble(None, async { Err("gated".to_string()) }, |_| async { None }).await;
		assert_eq!(failed.err().as_deref(), Some("gated"));
		let alone = assemble(None, async { Ok(json!({ "data": {} })) }, |_| async { None }).await.unwrap();
		assert!(alone.comments.is_none());
		assert_eq!(alone.sort, "confidence");
	}
}
