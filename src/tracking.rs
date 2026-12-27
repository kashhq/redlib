//! Removes tracking parameters from links that leave redlib. Used by `rewrite`: `format_url` (link
//! posts) and `rewrite_urls` (every link in a body).

/// Click and campaign ids that ad networks and mailing tools add to any site's links. `utm_*` is
/// matched by prefix. Only names that mean nothing to the page itself belong here.
const ANYWHERE: &[&str] = &[
	"_hsenc",
	"_hsmi",
	"dclid",
	"fbclid",
	"gbraid",
	"gclid",
	"gclsrc",
	"igsh",
	"igshid",
	"mc_cid",
	"mc_eid",
	"mkt_tok",
	"msclkid",
	"oly_anon_id",
	"oly_enc_id",
	"rb_clickid",
	"ttclid",
	"twclid",
	"vero_id",
	"wbraid",
	"yclid",
];

/// Share ids whose names are too common to remove from every site.
const PER_SITE: &[(&[&str], &[&str])] = &[
	(&["youtube.com", "youtu.be", "spotify.com"], &["si"]),
	(&["twitter.com", "x.com"], &["s", "t", "ref_src", "ref_url"]),
];

/// `url` without its tracking parameters, every other byte as it was. Takes a plain URL or one
/// escaped for an HTML attribute (`&amp;`), so a body needs no unescaping.
pub(crate) fn strip_tracking(url: &str) -> String {
	// A `?` after the `#` belongs to the fragment, not to a query.
	let Some((page, rest)) = url.split_once('?').filter(|(page, _)| !page.contains('#')) else {
		return url.to_string();
	};
	let host = page.split_once("://").map_or("", |(_, rest)| rest.split('/').next().unwrap_or_default());
	let on = |site: &&str| host == *site || host.strip_suffix(*site).is_some_and(|sub| sub.ends_with('.'));
	let tracks = |parameter: &str| {
		let name = parameter.split('=').next().unwrap_or_default();
		name.starts_with("utm_") || ANYWHERE.contains(&name) || PER_SITE.iter().any(|(sites, names)| names.contains(&name) && sites.iter().any(on))
	};

	let (query, fragment) = rest.find('#').map_or((rest, ""), |at| rest.split_at(at));
	let separator = if query.contains("&amp;") { "&amp;" } else { "&" };
	let kept: Vec<&str> = query.split(separator).filter(|parameter| !tracks(parameter)).collect();
	if kept.is_empty() {
		format!("{page}{fragment}")
	} else {
		format!("{page}?{}{fragment}", kept.join(separator))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tracking_parameters_go_and_the_rest_stays_as_written() {
		for (url, clean) in [
			("https://a.com/x?utm_source=reddit&utm_medium=social", "https://a.com/x"),
			("https://a.com/x?id=1&fbclid=z&q=a%20b+c&gclid=2", "https://a.com/x?id=1&q=a%20b+c"),
			("https://a.com/x?utm_source=r&amp;id=1&amp;utm_medium=s&amp;p=2", "https://a.com/x?id=1&amp;p=2"),
			("https://a.com/x?utm_source=r#part", "https://a.com/x#part"),
			("https://youtu.be/abc?si=share&t=42", "https://youtu.be/abc?t=42"),
			("https://www.youtube.com/watch?v=abc&si=share", "https://www.youtube.com/watch?v=abc"),
			("https://x.com/u/status/1?s=20&t=abc", "https://x.com/u/status/1"),
		] {
			assert_eq!(strip_tracking(url), clean);
			assert_eq!(strip_tracking(clean), clean, "a second pass changes nothing");
		}
	}

	#[test]
	fn links_without_tracking_are_untouched() {
		for url in [
			"https://a.com/x",
			"https://a.com/x?",
			"https://a.com/x?&a=1&&b",
			"https://a.com/x#?utm_source=in-the-fragment",
			// Another site's `si`, `s` and `t`, and names that only look alike.
			"https://a.com/?si=1&s=2&t=3",
			"https://notx.com/?s=1",
			"https://a.com/?utm=1&my_gclid=2&next=utm_source",
			"/r/rust?sort=new",
			"",
		] {
			assert_eq!(strip_tracking(url), url);
		}
	}
}
