use serde::{Deserialize, Serialize};
use std::{env::var, fs::read_to_string, sync::LazyLock};

/// This is the local static that is initialized at runtime (technically at
/// first request) and contains the instance settings.
pub static CONFIG: LazyLock<Config> = LazyLock::new(Config::load);

/// This serves as the frontend for an archival API - on removed comments, this URL
/// will be the base of a link, to display removed content (on another site).
pub const DEFAULT_PUSHSHIFT_FRONTEND: &str = "undelete.pullpush.io";

/// Declares `Config` from one line per setting: its field, its name in the environment and the
/// config file, and the name the config file had under Libreddit.
macro_rules! config {
	($($field:ident: $name:literal $(| $legacy:literal)?,)*) => {
		/// The settings from the environment and the config file; None where neither sets one.
		#[derive(Default, Serialize, Deserialize, Clone, Debug)]
		pub struct Config {
			$(#[serde(rename = $name $(, alias = $legacy)?)] pub(crate) $field: Option<String>,)*
		}

		impl Config {
			/// The environment first (`REDLIB_*`, then the legacy `LIBREDDIT_*`), then the config file.
			pub fn load() -> Self {
				let file = |name: &str| toml::from_str::<Self>(&read_to_string(name).ok()?).ok();
				let file = file("redlib.toml").or_else(|| file("libreddit.toml")).unwrap_or_default();
				let env = |name: &str| var(name).or_else(|_| var(name.replace("REDLIB_", "LIBREDDIT_"))).ok();
				Self { $($field: env($name).or(file.$field),)* }
			}
		}

		fn get_setting_from_config(name: &str, config: &Config) -> Option<String> {
			match name {
				$($name => config.$field.clone(),)*
				_ => None,
			}
		}
	};
}

// A new setting is a line here, one in `instance_info::InstanceInfo`'s two renderings, README.md and
// .env.example. `default_feeds` is the fork's own: `Name:sub1+sub2|Name2:sub3`, in display order;
// instance config, not a user preference (see utils::FEEDS).
config! {
	sfw_only: "REDLIB_SFW_ONLY" | "LIBREDDIT_SFW_ONLY",
	default_theme: "REDLIB_DEFAULT_THEME" | "LIBREDDIT_DEFAULT_THEME",
	default_front_page: "REDLIB_DEFAULT_FRONT_PAGE" | "LIBREDDIT_DEFAULT_FRONT_PAGE",
	default_layout: "REDLIB_DEFAULT_LAYOUT" | "LIBREDDIT_DEFAULT_LAYOUT",
	default_wide: "REDLIB_DEFAULT_WIDE" | "LIBREDDIT_DEFAULT_WIDE",
	default_comment_sort: "REDLIB_DEFAULT_COMMENT_SORT" | "LIBREDDIT_DEFAULT_COMMENT_SORT",
	default_post_sort: "REDLIB_DEFAULT_POST_SORT" | "LIBREDDIT_DEFAULT_POST_SORT",
	default_blur_spoiler: "REDLIB_DEFAULT_BLUR_SPOILER" | "LIBREDDIT_DEFAULT_BLUR_SPOILER",
	default_show_nsfw: "REDLIB_DEFAULT_SHOW_NSFW" | "LIBREDDIT_DEFAULT_SHOW_NSFW",
	default_blur_nsfw: "REDLIB_DEFAULT_BLUR_NSFW" | "LIBREDDIT_DEFAULT_BLUR_NSFW",
	default_use_hls: "REDLIB_DEFAULT_USE_HLS" | "LIBREDDIT_DEFAULT_USE_HLS",
	default_hide_hls_notification: "REDLIB_DEFAULT_HIDE_HLS_NOTIFICATION" | "LIBREDDIT_DEFAULT_HIDE_HLS_NOTIFICATION",
	default_hide_awards: "REDLIB_DEFAULT_HIDE_AWARDS" | "LIBREDDIT_DEFAULT_HIDE_AWARDS",
	default_hide_sidebar_and_summary: "REDLIB_DEFAULT_HIDE_SIDEBAR_AND_SUMMARY" | "LIBREDDIT_DEFAULT_HIDE_SIDEBAR_AND_SUMMARY",
	default_hide_score: "REDLIB_DEFAULT_HIDE_SCORE" | "LIBREDDIT_DEFAULT_HIDE_SCORE",
	default_subscriptions: "REDLIB_DEFAULT_SUBSCRIPTIONS" | "LIBREDDIT_DEFAULT_SUBSCRIPTIONS",
	default_filters: "REDLIB_DEFAULT_FILTERS" | "LIBREDDIT_DEFAULT_FILTERS",
	default_disable_visit_reddit_confirmation: "REDLIB_DEFAULT_DISABLE_VISIT_REDDIT_CONFIRMATION" | "LIBREDDIT_DEFAULT_DISABLE_VISIT_REDDIT_CONFIRMATION",
	banner: "REDLIB_BANNER" | "LIBREDDIT_BANNER",
	robots_disable_indexing: "REDLIB_ROBOTS_DISABLE_INDEXING" | "LIBREDDIT_ROBOTS_DISABLE_INDEXING",
	pushshift: "REDLIB_PUSHSHIFT_FRONTEND" | "LIBREDDIT_PUSHSHIFT_FRONTEND",
	enable_rss: "REDLIB_ENABLE_RSS",
	full_url: "REDLIB_FULL_URL",
	default_remove_default_feeds: "REDLIB_DEFAULT_REMOVE_DEFAULT_FEEDS",
	default_feeds: "REDLIB_DEFAULT_FEEDS",
}

/// Retrieves setting from environment variable or config file.
pub fn get_setting(name: &str) -> Option<String> {
	get_setting_from_config(name, &CONFIG)
}

#[cfg(test)]
mod tests {
	use super::*;
	use {sealed_test::prelude::*, std::fs::write};

	#[test]
	fn test_deserialize() {
		// Must handle empty input
		let result = toml::from_str::<Config>("");
		assert!(result.is_ok(), "Error: {}", result.unwrap_err());
	}

	#[test]
	#[sealed_test(env = [("REDLIB_SFW_ONLY", "on")])]
	fn test_env_var() {
		assert!(crate::utils::sfw_only())
	}

	#[test]
	#[sealed_test]
	fn test_config() {
		let config_to_write = r#"REDLIB_DEFAULT_COMMENT_SORT = "best""#;
		write("redlib.toml", config_to_write).unwrap();
		assert_eq!(get_setting("REDLIB_DEFAULT_COMMENT_SORT"), Some("best".into()));
	}

	#[test]
	#[sealed_test]
	fn test_config_legacy() {
		let config_to_write = r#"LIBREDDIT_DEFAULT_COMMENT_SORT = "best""#;
		write("libreddit.toml", config_to_write).unwrap();
		assert_eq!(get_setting("REDLIB_DEFAULT_COMMENT_SORT"), Some("best".into()));
	}

	#[test]
	#[sealed_test(env = [("LIBREDDIT_SFW_ONLY", "on")])]
	fn test_env_var_legacy() {
		assert!(crate::utils::sfw_only())
	}

	#[test]
	#[sealed_test(env = [("REDLIB_DEFAULT_COMMENT_SORT", "top")])]
	fn test_env_config_precedence() {
		let config_to_write = r#"REDLIB_DEFAULT_COMMENT_SORT = "best""#;
		write("redlib.toml", config_to_write).unwrap();
		assert_eq!(get_setting("REDLIB_DEFAULT_COMMENT_SORT"), Some("top".into()))
	}

	#[test]
	#[sealed_test(env = [("REDLIB_DEFAULT_COMMENT_SORT", "top")])]
	fn test_alt_env_config_precedence() {
		let config_to_write = r#"REDLIB_DEFAULT_COMMENT_SORT = "best""#;
		write("redlib.toml", config_to_write).unwrap();
		assert_eq!(get_setting("REDLIB_DEFAULT_COMMENT_SORT"), Some("top".into()))
	}

	#[test]
	#[sealed_test(env = [("REDLIB_DEFAULT_SUBSCRIPTIONS", "news+bestof")])]
	fn test_default_subscriptions() {
		assert_eq!(get_setting("REDLIB_DEFAULT_SUBSCRIPTIONS"), Some("news+bestof".into()));
	}

	#[test]
	#[sealed_test(env = [("REDLIB_DEFAULT_FILTERS", "news+bestof")])]
	fn test_default_filters() {
		assert_eq!(get_setting("REDLIB_DEFAULT_FILTERS"), Some("news+bestof".into()));
	}

	#[test]
	#[sealed_test]
	fn test_pushshift() {
		let config_to_write = r#"REDLIB_PUSHSHIFT_FRONTEND = "https://api.pushshift.io""#;
		write("redlib.toml", config_to_write).unwrap();
		assert!(get_setting("REDLIB_PUSHSHIFT_FRONTEND").is_some());
		assert_eq!(get_setting("REDLIB_PUSHSHIFT_FRONTEND"), Some("https://api.pushshift.io".into()));
	}
}
