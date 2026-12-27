//! Which listed threads the reader has opened, and how many comments each gained since
//! (`db::visited`). Used by the listing pages: subreddit, search and user.

use crate::db;
use crate::model::Post;
use std::collections::HashMap;

/// Set `viewed` and `new_comments` on the posts of one page, with one query.
pub fn mark_viewed(posts: &mut [Post]) {
	let ids: Vec<&str> = posts.iter().filter(|post| is_thread(post)).map(|post| post.id.as_str()).collect();
	if ids.is_empty() {
		return;
	}
	let visited = db::visited(&ids);
	for post in posts.iter_mut().filter(|post| is_thread(post)) {
		(post.viewed, post.new_comments) = gained(&visited, &post.id, post.num_comments);
	}
}

/// A user's comments are listed as posts without a title, and a comment id can equal a post's.
fn is_thread(post: &Post) -> bool {
	!post.title.is_empty()
}

/// Never negative: deletions, or a listing cached before the visit, can lower the count.
fn gained(visited: &HashMap<String, i64>, id: &str, num_comments: i64) -> (bool, i64) {
	visited.get(id).map_or((false, 0), |seen| (true, (num_comments - seen).max(0)))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn gained_counts_comments_since_the_visit() {
		let visited = HashMap::from([("a".to_string(), 10)]);
		assert_eq!(gained(&visited, "a", 14), (true, 4));
		assert_eq!(gained(&visited, "a", 8), (true, 0));
		assert_eq!(gained(&visited, "b", 14), (false, 0));
	}
}
