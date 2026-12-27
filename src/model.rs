//! The Reddit things redlib renders (posts, comments, flair, polls, awards, users, subreddits)
//! and their parsing from Reddit's JSON. Post media is `media::Media`.

#![allow(clippy::cmp_owned)]

use crate::client::distrust_listing;
use crate::config::get_setting;
use crate::media::{GalleryMedia, Media};
use crate::rewrite::{format_url, rewrite_urls};
use crate::sources::json;
use crate::utils::{format_num, time, to_absolute_url, val};
use askama::Template;
use serde_json::Value;
use std::collections::HashSet;

/// Post flair with content, background color and foreground color
pub struct Flair {
	pub flair_parts: Vec<FlairPart>,
	pub text: String,
	pub background_color: String,
	pub foreground_color: String,
}

/// Part of flair, either emoji or text
#[derive(Clone)]
pub struct FlairPart {
	pub flair_part_type: String,
	pub value: String,
}

impl FlairPart {
	pub fn parse(flair_type: &str, rich_flair: Option<&Vec<Value>>, text_flair: Option<&str>) -> Vec<Self> {
		match (flair_type, rich_flair, text_flair) {
			// Emoji and text parts
			("richtext", Some(parts), _) => parts
				.iter()
				.map(|part| {
					let value = |name: &str| part[name].as_str().unwrap_or_default();
					Self {
						flair_part_type: value("e").to_string(),
						value: match value("e") {
							"text" => value("t").to_string(),
							"emoji" => format_url(value("u")),
							_ => String::new(),
						},
					}
				})
				.collect(),
			("text", _, Some(text)) => vec![Self {
				flair_part_type: "text".to_string(),
				value: text.to_string(),
			}],
			_ => Vec::new(),
		}
	}
}

pub struct Author {
	pub name: String,
	pub flair: Flair,
	pub distinguished: String,
}

pub struct Poll {
	pub poll_options: Vec<PollOption>,
	pub voting_end_timestamp: (String, String),
	pub total_vote_count: u64,
}

impl Poll {
	pub fn parse(poll_data: &Value) -> Option<Self> {
		poll_data.as_object()?;

		let total_vote_count = poll_data["total_vote_count"].as_u64()?;
		// voting_end_timestamp is in the format of milliseconds
		let voting_end_timestamp = time(poll_data["voting_end_timestamp"].as_f64()? / 1000.0);
		let poll_options = PollOption::parse(&poll_data["options"])?;

		Some(Self {
			poll_options,
			voting_end_timestamp,
			total_vote_count,
		})
	}

	pub fn most_votes(&self) -> u64 {
		self.poll_options.iter().filter_map(|o| o.vote_count).max().unwrap_or(0)
	}
}

pub struct PollOption {
	pub id: u64,
	pub text: String,
	pub vote_count: Option<u64>,
}

impl PollOption {
	pub fn parse(options: &Value) -> Option<Vec<Self>> {
		Some(
			options
				.as_array()?
				.iter()
				.filter_map(|option| {
					// For each poll option

					// we can't just use as_u64() because "id": String("...") and serde would parse it as None
					let id = option["id"].as_str()?.parse::<u64>().ok()?;
					let text = option["text"].as_str()?.to_owned();
					let vote_count = option["vote_count"].as_u64();

					// Construct PollOption items
					Some(Self { id, text, vote_count })
				})
				.collect::<Vec<Self>>(),
		)
	}
}

/// Post flags with NSFW and stickied
pub struct Flags {
	pub spoiler: bool,
	pub nsfw: bool,
	pub stickied: bool,
}

/// Post containing content, metadata and media
pub struct Post {
	pub id: String,
	pub title: String,
	pub community: String,
	pub body: String,
	pub author: Author,
	pub permalink: String,
	pub link_title: String,
	pub poll: Option<Poll>,
	pub score: (String, String),
	pub upvote_ratio: i64,
	pub post_type: String,
	pub flair: Flair,
	pub flags: Flags,
	pub thumbnail: Media,
	pub media: Media,
	pub domain: String,
	pub rel_time: String,
	pub created: String,
	pub created_ts: u64,
	pub num_duplicates: u64,
	pub comments: (String, String),
	pub num_comments: i64,
	pub gallery: Vec<GalleryMedia>,
	pub awards: Vec<Award>,
	pub nsfw: bool,
	pub out_url: Option<String>,
	pub ws_url: String,
	pub is_saved: bool,
	/// Whether the reader opened this thread before, and how many comments it gained since. Set on
	/// listings by `visits::mark_viewed`.
	pub viewed: bool,
	pub new_comments: i64,
}

impl Post {
	/// Fetch posts of a user or subreddit and return a vector of posts and the "after" value
	pub async fn fetch(path: &str, quarantine: bool) -> Result<(Vec<Self>, String), String> {
		let res = json(path.to_string(), quarantine).await?;

		// Fetch the list of posts from the JSON response
		// No `children` at all (an empty listing still has `[]`): Reddit sent something else to
		// this token. See client::distrust_listing.
		let Some(post_list) = res["data"]["children"].as_array() else {
			return Err(distrust_listing(path, quarantine, &res).await);
		};

		let posts = post_list.iter().map(listed_post).collect();
		Ok((posts, res["data"]["after"].as_str().unwrap_or_default().to_string()))
	}
}

#[derive(Template)]
#[template(path = "comment.html")]
/// Comment with content, post, score and data/time that it was posted
pub struct Comment {
	pub id: String,
	pub kind: String,
	pub parent_id: String,
	pub parent_kind: String,
	pub post_link: String,
	pub post_author: String,
	pub body: String,
	pub author: Author,
	pub score: (String, String),
	pub rel_time: String,
	pub created: String,
	pub edited: (String, String),
	pub replies: Vec<Comment>,
	pub highlighted: bool,
	pub awards: Vec<Award>,
	pub collapsed: bool,
	pub is_filtered: bool,
	/// Posted since the reader's previous visit (`CommentContext::new_since`).
	pub is_new: bool,
	pub more_count: i64,
	/// Where a "more" placeholder links (`comments::build_comment`): its GraphQL cursor when it
	/// has one, else the parent comment's page.
	pub more_href: String,
	/// The reader's `hide_score` and `hide_awards` settings.
	pub hide_score: bool,
	pub hide_awards: bool,
}

#[derive(Clone)]
pub struct Award {
	pub name: String,
	pub icon_url: String,
	pub count: i64,
}

impl Award {
	/// Reddit's `all_awardings`.
	pub fn parse(items: &Value) -> Vec<Self> {
		let award = |item: &Value| Self {
			name: item["name"].as_str().unwrap_or_default().to_string(),
			icon_url: format_url(item["resized_icons"][0]["url"].as_str().unwrap_or_default()),
			count: item["count"].as_i64().unwrap_or(1),
		};
		items.as_array().into_iter().flatten().map(award).collect()
	}
}

#[derive(Default)]
/// User struct containing metadata about user
pub struct User {
	pub name: String,
	pub title: String,
	pub icon: String,
	pub karma: i64,
	pub created: String,
	pub banner: String,
	pub description: String,
	pub nsfw: bool,
}

#[derive(Default)]
/// Subreddit struct containing metadata about community
pub struct Subreddit {
	pub name: String,
	pub title: String,
	pub description: String,
	pub info: String,
	pub icon: String,
	pub members: (String, String),
	pub active: (String, String),
	pub wiki: bool,
	pub nsfw: bool,
}

/// Filters a `Vec<Post>` by the given `HashSet` of filters (each filter being
/// a subreddit name or a user name). If a `Post`'s subreddit or author is
/// found in the filters, it is removed.
///
/// The first value of the return tuple is the number of posts filtered. The
/// second return value is `true` if all posts were filtered.
pub fn filter_posts(posts: &mut Vec<Post>, filters: &HashSet<String>) -> (u64, bool) {
	let before = posts.len();
	posts.retain(|p| !(filters.contains(&p.community) || filters.contains(&["u_", &p.author.name].concat())));
	((before - posts.len()) as u64, before > 0 && posts.is_empty())
}

/// A post on a listing. A profile's comments are listed too: they have `body_html`, not
/// `selftext_html`.
fn listed_post(post: &Value) -> Post {
	let mut body = rewrite_urls(&val(post, "selftext_html"));
	if body.is_empty() {
		body = rewrite_urls(&val(post, "body_html"));
	}
	let mut listed = build_post(post, body);
	if post["data"]["hide_score"] == true {
		listed.score = ("\u{2022}".to_string(), "Hidden".to_string());
	}
	listed
}

/// The post of a thread page: its body also says when a moderator removed it, and renders fenced
/// code, which `selftext_html` does not.
pub fn parse_post(post: &Value) -> Post {
	let selftext = val(post, "selftext");
	let body = if val(post, "removed_by_category") == "moderator" {
		format!(
			"<div class=\"md\"><p>[removed] — <a href=\"https://{}{}\">view removed post</a></p></div>",
			get_setting("REDLIB_PUSHSHIFT_FRONTEND").unwrap_or_else(|| String::from(crate::config::DEFAULT_PUSHSHIFT_FRONTEND)),
			val(post, "permalink"),
		)
	} else if selftext.contains("```") {
		let mut html_output = String::new();
		pulldown_cmark::html::push_html(&mut html_output, pulldown_cmark::Parser::new(&selftext));
		rewrite_urls(&html_output)
	} else {
		rewrite_urls(&val(post, "selftext_html"))
	};
	build_post(post, body)
}

/// Everything about a post but its body, which listings and threads read differently.
fn build_post(post: &Value, body: String) -> Post {
	let data = &post["data"];
	let flag = |name: &str| data[name].as_bool().unwrap_or_default();
	let int = |name: &str| data[name].as_i64().unwrap_or_default();
	let created_utc = data["created_utc"].as_f64().unwrap_or_default();
	let (rel_time, created) = time(created_utc);
	let (post_type, media, gallery) = Media::parse(data);
	Post {
		id: val(post, "id"),
		title: val(post, "title"),
		community: val(post, "subreddit"),
		body,
		author: Author {
			name: val(post, "author"),
			flair: Flair {
				flair_parts: FlairPart::parse(
					data["author_flair_type"].as_str().unwrap_or_default(),
					data["author_flair_richtext"].as_array(),
					data["author_flair_text"].as_str(),
				),
				text: val(post, "link_flair_text"),
				background_color: val(post, "author_flair_background_color"),
				foreground_color: val(post, "author_flair_text_color"),
			},
			distinguished: val(post, "distinguished"),
		},
		permalink: val(post, "permalink"),
		link_title: val(post, "link_title"),
		poll: Poll::parse(&data["poll_data"]),
		score: format_num(int("score")),
		upvote_ratio: (data["upvote_ratio"].as_f64().unwrap_or(1.0) * 100.0) as i64,
		post_type,
		media,
		thumbnail: Media {
			url: format_url(val(post, "thumbnail").as_str()),
			alt_url: String::new(),
			width: int("thumbnail_width"),
			height: int("thumbnail_height"),
			poster: String::new(),
			download_name: String::new(),
		},
		flair: Flair {
			flair_parts: FlairPart::parse(
				data["link_flair_type"].as_str().unwrap_or_default(),
				data["link_flair_richtext"].as_array(),
				data["link_flair_text"].as_str(),
			),
			text: val(post, "link_flair_text"),
			background_color: val(post, "link_flair_background_color"),
			foreground_color: if val(post, "link_flair_text_color") == "dark" {
				"black".to_string()
			} else {
				"white".to_string()
			},
		},
		flags: Flags {
			spoiler: flag("spoiler"),
			nsfw: flag("over_18"),
			stickied: flag("stickied") || flag("pinned"),
		},
		domain: val(post, "domain"),
		rel_time,
		created,
		created_ts: created_utc.round() as u64,
		num_duplicates: data["num_duplicates"].as_u64().unwrap_or(0),
		comments: format_num(int("num_comments")),
		num_comments: int("num_comments"),
		gallery,
		awards: Award::parse(&data["all_awardings"]),
		nsfw: flag("over_18"),
		ws_url: val(post, "websocket_url"),
		out_url: data["url_overridden_by_dest"].as_str().map(str::to_string),
		is_saved: false,
		viewed: false,
		new_comments: 0,
	}
}

/// Returns the absolute URL of a post, as needed by RSS feeds
pub fn get_post_url(post: &Post) -> String {
	match post.post_type.as_str() {
		"image" | "gallery" | "gif" | "video" => return to_absolute_url(&post.permalink),
		_ => {}
	}

	if let Some(out_url) = &post.out_url {
		return if out_url.starts_with("/r/") { to_absolute_url(out_url) } else { out_url.clone() };
	}

	to_absolute_url(&post.permalink)
}

#[cfg(test)]
mod tests {
	use super::*;
	use serde_json::json;

	#[test]
	fn listings_and_threads_read_a_post_differently() {
		let post = json!({"data": {"score": 5, "hide_score": true, "selftext": "```\nx\n```", "selftext_html": "<p>html</p>", "removed_by_category": null}});
		let (listed, opened) = (listed_post(&post), parse_post(&post));
		assert_eq!((listed.score.1.as_str(), opened.score.1.as_str()), ("Hidden", "5"));
		assert_eq!(listed.body, "<p>html</p>");
		assert!(opened.body.contains("<pre><code>"), "{}", opened.body);
		let comment = json!({"data": {"body_html": "<p>a comment</p>"}});
		assert_eq!(listed_post(&comment).body, "<p>a comment</p>");
	}

	#[tokio::test(flavor = "multi_thread")]
	#[ignore = "hits live reddit"]
	async fn test_fetching_subreddit_quarantined() {
		crate::oauth::init_oauth_client().await;
		let subreddit = Post::fetch("/r/drugs", true).await;
		assert!(subreddit.is_ok());
		assert!(!subreddit.unwrap().0.is_empty());
	}

	#[tokio::test(flavor = "multi_thread")]
	#[ignore = "hits live reddit"]
	async fn test_fetching_nsfw_subreddit() {
		crate::oauth::init_oauth_client().await;
		// Gonwild is a place for closed, Euclidean Geometric shapes to exchange their nth terms for karma; showing off their edges in a comfortable environment without pressure.
		// Find a good sub that is tagged NSFW but that actually isn't in case my future employers are watching (they probably are)
		// switched from randnsfw as it is no longer functional.
		let subreddit = Post::fetch("/r/gonwild", false).await;
		assert!(subreddit.is_ok());
		assert!(!subreddit.unwrap().0.is_empty());
	}

	#[tokio::test(flavor = "multi_thread")]
	#[ignore = "hits live reddit"]
	async fn test_fetching_ws() {
		crate::oauth::init_oauth_client().await;
		let subreddit = Post::fetch("/r/popular", false).await;
		assert!(subreddit.is_ok());
		for post in subreddit.unwrap().0 {
			assert!(post.ws_url.starts_with("wss://k8s-lb.wss.redditmedia.com/link/"));
		}
	}
}
