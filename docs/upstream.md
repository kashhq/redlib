# Upstream commits and PRs, one verdict each

Every commit on upstream `main` since the fork point (`a4d36e9`), and every upstream PR open at the last review. `make upstream-review` lists only what is newer than the marks in `.upstream-rev` (commits) and `.upstream-pr-rev` (PRs), so nothing here is looked at again, except a PR that has changed since. A review adds its rows here and moves both marks in the same PR. The policy is in [`fork.md`](fork.md#upstream-sync).

Verdicts: **taken**, have it (already in the fork), not needed (its code or purpose is not in the fork), no (would undo a deliberate difference, or is not wanted), deferred, owner's choice (a feature that fits but nobody has asked for).

## Commits

Reviewed through `ba116c1` (2026-10-21). All 23 were looked at again on 2026-12-26, when the fork began taking upstream's work by default.

| Commit | What | Verdict | Why |
|---|---|---|---|
| [`5ee7a72`](https://github.com/redlib-org/redlib/commit/5ee7a72) | fix dev container build failure | not needed | this fork has no dev container |
| [`e0d12f6`](https://github.com/redlib-org/redlib/commit/e0d12f6) | newer docker-in-docker for the dev container | not needed | as above |
| [`1779e4f`](https://github.com/redlib-org/redlib/commit/1779e4f) | sort in RSS feeds | not needed | RSS removed in v0.46.4 |
| [`23cf5f0`](https://github.com/redlib-org/redlib/commit/23cf5f0) | feed button URL | not needed | RSS removed in v0.46.4 |
| [`c5d2bba`](https://github.com/redlib-org/redlib/commit/c5d2bba) | resolve www.reddit.com through Fastly's dual-stack name | not needed | only adds IPv6, and the app this fork presents itself as does not do it |
| [`0a3e9cd`](https://github.com/redlib-org/redlib/commit/0a3e9cd) | encode the comments path | not needed | Reddit closed that route; comments come from GraphQL |
| [`98fd7a3`](https://github.com/redlib-org/redlib/commit/98fd7a3) | merge of #579 (dev container) | not needed | merge commit |
| [`eaffec9`](https://github.com/redlib-org/redlib/commit/eaffec9) | drop the "report an issue" links from error pages | have it | this fork's error page has no such links |
| [`2536df1`](https://github.com/redlib-org/redlib/commit/2536df1) | merge of #588 (RSS sort) | not needed | merge commit |
| [`bc8c9ec`](https://github.com/redlib-org/redlib/commit/bc8c9ec) | rate-limit counter wrapped below zero | have it | v0.42.7, `TokenManager::consume_request` |
| [`3b23d99`](https://github.com/redlib-org/redlib/commit/3b23d99) | lint and formatting | not needed | no behaviour change |
| [`57688c9`](https://github.com/redlib-org/redlib/commit/57688c9) | un-encode redirects from the encoded comments path | not needed | goes with `0a3e9cd` |
| [`30276a1`](https://github.com/redlib-org/redlib/commit/30276a1) | CI | not needed | own checks and publisher |
| [`6aef54e`](https://github.com/redlib-org/redlib/commit/6aef54e) | redditstatic link rewriting | **taken** | 2026-12-26; see below |
| [`42c5d6f`](https://github.com/redlib-org/redlib/commit/42c5d6f) | test for `6aef54e` | **taken** | 2026-12-26 |
| [`c023e39`](https://github.com/redlib-org/redlib/commit/c023e39) | musl toolchain download | not needed | own Dockerfile |
| [`4fa2a12`](https://github.com/redlib-org/redlib/commit/4fa2a12) | formatting of `6aef54e` | not needed | formatting only |
| [`27802ad`](https://github.com/redlib-org/redlib/commit/27802ad) | CI | not needed | own checks and publisher |
| [`2ec2e2d`](https://github.com/redlib-org/redlib/commit/2ec2e2d) | wreq rc.31, wreq-util rc.14 | deferred | a new TLS library can change how Reddit treats the instance, so it ships alone; [#114](https://github.com/kashhq/redlib/issues/114) |
| [`d222d06`](https://github.com/redlib-org/redlib/commit/d222d06) | CI | not needed | own checks and publisher |
| [`654e6e3`](https://github.com/redlib-org/redlib/commit/654e6e3) | `/settings/update` cleared subscriptions | have it | v0.42.7, `settings::set_cookies_method` |
| [`cf59966`](https://github.com/redlib-org/redlib/commit/cf59966) | release v0.40.0 | not needed | version bump |
| [`ba116c1`](https://github.com/redlib-org/redlib/commit/ba116c1) | pin a GitHub action | not needed | no GitHub Actions |

`6aef54e` had been skipped on 2026-10-24 as a cosmetic fix. It was not: a post or comment with a link to a host such as `xredditstatic.com` made `rewrite_urls` loop forever, which held a server thread at full CPU until a restart. Read the old code a commit replaces, not only its message.

## Open PRs

Reviewed 2026-12-26: 47 open.

| PR | What | Verdict | Why |
|---|---|---|---|
| [#133](https://github.com/redlib-org/redlib/pull/133) | Dockerfile install fix | not needed | own Dockerfile |
| [#179](https://github.com/redlib-org/redlib/pull/179) | DASH video with Video.js | not needed | hls.js already gives video with sound |
| [#181](https://github.com/redlib-org/redlib/pull/181) | DASH video with dash.js | not needed | as above |
| [#194](https://github.com/redlib-org/redlib/pull/194) | autoplay only visible videos | not needed | listings show no inline video |
| [#254](https://github.com/redlib-org/redlib/pull/254) | turn off certificate checks for debugging | no | weakens security |
| [#290](https://github.com/redlib-org/redlib/pull/290) | unblur on hover option | not needed | hover already unblurs |
| [#291](https://github.com/redlib-org/redlib/pull/291) | collapse by clicking the indent line | have it | clicking a comment's body collapses it |
| [#298](https://github.com/redlib-org/redlib/pull/298) | galleries as sliders | no | layout differs on purpose |
| [#378](https://github.com/redlib-org/redlib/pull/378) | separate light and dark themes | no | the System theme follows the device; themes differ on purpose |
| [#394](https://github.com/redlib-org/redlib/pull/394) | footer fixed to the bottom | no | layout differs on purpose |
| [#396](https://github.com/redlib-org/redlib/pull/396) | proxy pages panicked on a GitHub error | not needed | those pages were removed |
| [#400](https://github.com/redlib-org/redlib/pull/400) | load media straight from Reddit | no | shows the reader's address to Reddit |
| [#413](https://github.com/redlib-org/redlib/pull/413) | margins; drop paragraphs of only a zero-width space | **taken in part** | 2026-12-26, the empty paragraphs, in `rtjson.rs`; the margins are layout |
| [#422](https://github.com/redlib-org/redlib/pull/422) | keyboard navigation | owner's choice | j/k between comments; would be written afresh |
| [#435](https://github.com/redlib-org/redlib/pull/435) | dev container image | not needed | no dev container |
| [#454](https://github.com/redlib-org/redlib/pull/454) | keep settings when moving to another instance | not needed | one instance |
| [#460](https://github.com/redlib-org/redlib/pull/460) | strip tracking parameters from links | **taken** | 2026-12-26, written afresh in `tracking.rs`: always on, a short list instead of the `clearurls` crate |
| [#476](https://github.com/redlib-org/redlib/pull/476) | brotli 8 | not needed | no fix in it for this fork |
| [#486](https://github.com/redlib-org/redlib/pull/486) | README | not needed | own README |
| [#492](https://github.com/redlib-org/redlib/pull/492) | nix | not needed | nix files removed |
| [#517](https://github.com/redlib-org/redlib/pull/517) | Docker build | not needed | own Dockerfile |
| [#520](https://github.com/redlib-org/redlib/pull/520) | larger collapse button on phones | have it | 28 px toggles |
| [#521](https://github.com/redlib-org/redlib/pull/521) | default post sort ignored | have it | v0.43.2 |
| [#538](https://github.com/redlib-org/redlib/pull/538) | catppuccin themes | no | themes differ on purpose |
| [#539](https://github.com/redlib-org/redlib/pull/539) | lazy-load post images | no | tried on listing thumbnails 2026-12-26: 50 image requests before and after, since Chromium loads lazy images well before they are on screen |
| [#542](https://github.com/redlib-org/redlib/pull/542) | crash on an empty comment thread | have it | `templates/post.html` checks |
| [#545](https://github.com/redlib-org/redlib/pull/545) | download video with sound | owner's choice | ships ffmpeg to the browser, several MB |
| [#546](https://github.com/redlib-org/redlib/pull/546) | download a gallery | owner's choice | about 100 lines of script |
| [#548](https://github.com/redlib-org/redlib/pull/548) | rewrite on Axum | no | upstream calls it abandoned |
| [#549](https://github.com/redlib-org/redlib/pull/549) | rich:video and CMAF | have it | v0.43.2, from #506 |
| [#552](https://github.com/redlib-org/redlib/pull/552) | nix | not needed | nix files removed |
| [#556](https://github.com/redlib-org/redlib/pull/556) | Dockerfile build | not needed | own Dockerfile |
| [#560](https://github.com/redlib-org/redlib/pull/560) | share links to profile posts | have it | v0.43.2 |
| [#561](https://github.com/redlib-org/redlib/pull/561) | giphy in comments | have it | rendered from GraphQL |
| [#564](https://github.com/redlib-org/redlib/pull/564) | posts per page | no | unfinished; the GraphQL listings page by 25 |
| [#566](https://github.com/redlib-org/redlib/pull/566) | region for r/popular | no | the GraphQL feed is read without a region |
| [#568](https://github.com/redlib-org/redlib/pull/568) | source link setting | have it | the footer links this fork's running commit |
| [#572](https://github.com/redlib-org/redlib/pull/572) | RSS media | not needed | RSS removed |
| [#576](https://github.com/redlib-org/redlib/pull/576) | README | not needed | own README |
| [#577](https://github.com/redlib-org/redlib/pull/577) | Reddit's onion service | no | the GraphQL host is not on it |
| [#580](https://github.com/redlib-org/redlib/pull/580) | Windows builds | not needed | one Linux image |
| [#581](https://github.com/redlib-org/redlib/pull/581) | Dockerfiles | not needed | own Dockerfile |
| [#584](https://github.com/redlib-org/redlib/pull/584) | workflows and cross builds | not needed | no GitHub Actions |
| [#596](https://github.com/redlib-org/redlib/pull/596) | region kept while paging r/popular | no | goes with #566 |
| [#599](https://github.com/redlib-org/redlib/pull/599) | comments from Reddit's web pages | no | up to 30 requests a page; GraphQL replaced it |
| [#603](https://github.com/redlib-org/redlib/pull/603) | comments from GraphQL | have it | v0.43.0 |
| [#615](https://github.com/redlib-org/redlib/pull/615) | code of conduct | not needed | one-person fork |
