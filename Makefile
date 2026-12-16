# devkit/ is not tracked: .devkit-bootstrap.sh materializes the commit .devkit-rev pins (devkit
# docs/plans/2026-11-13-stop-vendoring.md). GNU make remakes this include, then restarts, so every
# target (install, the hooks' ci-* steps, check_tree) runs with devkit/ at the pin. SHELL is /bin/sh
# for this one rule because the repo's SHELL lives under devkit/bin. Not `-include`: that would hide
# a failed bootstrap. macOS's make 3.81 prints "No such file or directory" once before remaking it.
# The stanza saves and restores .DEFAULT_GOAL, so bare `make` runs help; on GitHub Actions an
# unreachable devkit is skipped (DEVKIT=0), but no workflow here runs make.
devkit_default_goal := $(.DEFAULT_GOAL)
include devkit/.devkit-materialized.mk
devkit/.devkit-materialized.mk: SHELL := /bin/sh
devkit/.devkit-materialized.mk: .devkit-rev .devkit-bootstrap.sh devkit/.devkit-materialized ; @./.devkit-bootstrap.sh --optional-on-actions && touch $@
devkit/.devkit-materialized: ;
DEVKIT := $(if $(devkit_skipped),0,1)
.DEFAULT_GOAL := $(devkit_default_goal)

# The repo's check API: check_tree's plan (scripts/ci/gate_plan.sh), the git hooks and the publisher
# host (`make publish`) call these targets and nothing else, so a check changes here, once.
#
# Rust comes from rust-toolchain.toml. make's SHELL puts the same pinned toolchain first on PATH
# for every recipe line and $(shell …) that check_tree and the hooks use, so a hand-run
# `make ci-quick` works on a machine with no Rust and no recipe can be the one left out
# (devkit decisions 2026-10-19 "Lanes own their Postgres port; recipes run on the pins"). Under
# check_tree or a hook the PATH is already built and the line skips it.
SHELL := devkit/bin/toolchain_shell.sh
CARGO ?= cargo
CI_IMAGE ?= redlib:ci
# The image's APP_VERSION, and what ci-smoke asserts the binary and the OCI label report: the bare
# 7-char sha, as publish.sh passes it; check_tree passes gate-$PR (scripts/ci/gate_plan.sh) because
# its check build is never the one that ships.
CI_BUILD_VERSION ?= $(shell git rev-parse --short=7 HEAD)

.PHONY: help ci-quick ci-guards ci-lint ci-typecheck ci-unit test-live ci-image ci-smoke publish install hooks-check devkit-sync devkit-check toolchain-check workflows-check docs-check release-check secrets-check secrets-staged upstream-review

# -h: MAKEFILE_LIST also holds the stanza's include, and grep over two files prefixes each match
# with its file name, which the awk then printed in place of the target.
help: ## list targets
	@grep -hE '^[a-z-]+:.*## ' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-16s %s\n", $$1, $$2}'

# The union recipe: check_tree runs ci-quick; the two git hooks run its parts
# (scripts/ci/hooks.conf, devkit README "Git hooks"): pre-commit the seconds-long ci-guards,
# secrets-staged and ci-lint, pre-push ci-typecheck and ci-unit. A new quick check goes into a
# part, and a new part into both ci-quick and one hook, or the hooks stop covering the plan.
# Guards first: an in-repo devkit/ edit, a disagreeing Rust pin or an unpinned action fails
# before anything compiles.
ci-quick: ci-guards secrets-check ci-lint ci-typecheck ## guards, secrets, fmt and clippy (the plan's quick job)

ci-guards: devkit-check toolchain-check workflows-check docs-check release-check ## pre-commit: the repo guards, no compile

# rustfmt parses without compiling, so it stays seconds.
ci-lint: ## pre-commit: cargo fmt --check
	$(CARGO) fmt --all -- --check

# clippy is `cargo check` plus its lints: the compile is the cost, so it is pre-push's typecheck.
# It denies cognitive_complexity over clippy.toml's threshold (15) (docs/decisions.md 2026-10-17),
# and -D warnings denies rustc's dead_code too.
ci-typecheck: ## pre-push: clippy -D warnings, cognitive complexity 15
	$(CARGO) clippy --locked --all-targets -- -D warnings -D clippy::cognitive_complexity

# Offline and deterministic: every test that calls live Reddit is #[ignore = "hits live reddit"]
# (Reddit rate-limits and blocks runner IPs, so they cannot gate a PR). Run those with test-live.
# tier_guard only queues the tier on the machine's test pool: no time budget or test-count floor
# (devkit 2026-12-15), so after a cfg/feature change check the passed count did not drop. No
# `--floor cargo`: the clock shift reaches pytest and vitest only, and a cargo floor under a
# shift exits 2.
ci-unit: ## cargo test, offline (live-Reddit tests are #[ignore]d), under devkit's tier guard
	devkit/bin/tier_guard.sh unit -- $(CARGO) test --locked

# Not part of any gate. Serial on purpose: client::CLIENT is one process-wide pooled HTTP client,
# and every #[tokio::test] owns its own runtime. In parallel, a test's runtime shuts down while
# another test is using a pooled connection driven by it, and requests fail with "SendRequest".
test-live: ## the #[ignore]d tests that call live Reddit (needs outbound network)
	$(CARGO) test --locked -- --ignored --test-threads=1

# Build only (devkit-check's publish contract): the plan runs ci-image then ci-smoke as two jobs,
# and devkit/bin/publish.sh runs both on the publisher host before it pushes. Builds for the host's
# platform (the Dockerfile picks its builder by TARGETARCH), so a build on the arm64 Mac compiles
# natively instead of under QEMU (issue #7), and the publisher host builds the amd64 image it ships.
ci-image: ## build Dockerfile as $(CI_IMAGE) with APP_VERSION=$(CI_BUILD_VERSION)
	DOCKER_CALL_TIMEOUT=900 devkit/bin/docker_bounded.sh build --build-arg APP_VERSION="$(CI_BUILD_VERSION)" -t $(CI_IMAGE) .

# The boot cannot reach a listener offline, so scripts/ci/smoke_image.sh runs the binary's
# --version instead (its header says why).
ci-smoke: ## run $(CI_IMAGE)'s binary offline; it and the OCI version label must report $(CI_BUILD_VERSION)
	devkit/bin/tier_guard.sh smoke -- scripts/ci/smoke_image.sh "$(CI_IMAGE)" "$(CI_BUILD_VERSION)"

# Run by the publisher host's devkit-publish@redlib.timer (main checked at most once per 3 h), never by hand on a Mac
# (it refuses anything but native amd64). devkit README "Publish".
publish: ## move ghcr.io/kashhq/redlib:latest to a main check_tree proved green (publisher host only)
	devkit/bin/publish.sh .

# --fix rewrites core.hooksPath, so a tool that repointed it is undone by the next install.
install: devkit-check ## one-time per checkout/worktree: install the git hooks (.githooks, steps in scripts/ci/hooks.conf)
	devkit/bin/hooks_check.sh --fix

hooks-check: ## core.hooksPath must be .githooks, with executable pre-commit and pre-push
	devkit/bin/hooks_check.sh

devkit-sync: ## bump the devkit pin in .devkit-rev; any make materializes devkit/ at it
	devkit/bin/devkit-sync.sh

devkit-check: ## part of ci-quick: devkit/ matches the .devkit-rev pin
	devkit/bin/devkit-check.sh

upstream-review: ## the upstream redlib commits after .upstream-rev, to port or skip (docs/fork.md "Upstream sync")
	scripts/upstream_review.sh

toolchain-check: ## part of ci-quick: one Rust version string
	devkit/bin/toolchain_check.sh

workflows-check: ## part of ci-quick: SHA pins, draft skip, one PR job, uncancellable pushes
	devkit/bin/workflows_check.sh

docs-check: ## part of ci-quick: AGENTS.md real, CLAUDE.md symlink, decisions.md
	devkit/bin/docs_check.sh

secrets-check: ## part of ci-quick: no committed credentials (fixtures in scripts/ci/secrets_allow.txt)
	devkit/bin/secrets_check.sh .

secrets-staged: ## pre-commit's half of secrets-check: the staged paths only (check_tree scans the tree)
	devkit/bin/secrets_check.sh --staged .

release-check: ## part of ci-quick: APP_VERSION baked into the image (ARG/ENV/LABEL), never set by compose
	devkit/bin/release_check.sh
