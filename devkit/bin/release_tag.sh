#!/usr/bin/env bash
# Cut a release: give an already-shipped commit a name. A release is a pointer, never a build
# (devkit decisions 2026-11-25): the annotated git tag `v<version>` on a commit that carries a
# `ship-*` tag (ship_tag.sh), the image tags `<version>` and `<major>.<minor>` on that commit's
# `sha-<7>` image (no rebuild: the digest the publisher shipped), which registry_prune.sh then
# keeps forever, and a GitHub Release whose notes are the squash titles since the previous
# release. APP_VERSION stays the bare sha7 the image was built with.
#
# Usage: devkit/bin/release_tag.sh <version> [<commit>] [--dry-run]   (run in the repo checkout;
#        the repo's `make release VERSION=x.y.z [SHA=<commit>] [DRY_RUN=1]`)
#   <version>  <major>.<minor>.<patch>, each 0-999 with no leading zero and no `v`
#              (bin/_ghcr_lib.sh DEVKIT_RELEASE_VERSION_ERE)
#   <commit>   default: the commit of the newest `ship-*` tag (by tag date)
#   --dry-run  check everything, read the registry, print every action and the notes; change nothing
# Reads origin/main's scripts/ci/gate_plan.sh: GATE_SLUG (required) and PUBLISH_IMAGE (a plan with
# none releases the git tag and the Release only).
# Output: `RELEASE plan: …`, the notes, then one `RELEASE <stage> run: <command>` line per change
#   (`would run:` under --dry-run), then one summary line `RELEASE v<version> <sha7> released|planned`.
#   Exit 0 ok, 1 refused or failed (the line says what was done and what to run next), 2 usage or
#   a missing tool.
#
# Why it is shaped this way:
# - Refused, never moved or guessed: a commit that never shipped (no `ship-*` tag, or not on
#   main), a `v<version>` that exists, a commit already released under another version, and a
#   version below one released in the same <major>.<minor> (it would move `<major>.<minor>`
#   backward). A missing `sha-<7>` image (pruned before the release) is refused too: the release
#   would name an image nobody can pull.
# - Every check runs before the first change, and the changes go git tag, then image tags, then
#   Release. The tag push is first because it is the atomic claim of the version: a rejected push
#   (someone else pushed `v<version>`) leaves nothing else moved, and the local tag is removed.
#   Every later step is idempotent, so a failure anywhere after the claim is rerun as is: when
#   `v<version>` is on origin and names this same commit the rerun skips the tag, re-points the
#   image tags (same digest) and creates the Release unless one exists. When it names another
#   commit the rerun refuses loudly and moves nothing.
# - Origin's tags are read from `refs/release-origin/tags/*`, a namespace this script force-updates,
#   never from `refs/tags/*`: fetching into refs/tags would clobber (or be refused by) a local tag of
#   the same name. A local-only `v<version>` is refused, never reused.
# - A version is refused when it is below one released in the same <major>.<minor> by patch number,
#   or when its commit is an ancestor of such a release's commit (the floating `<major>.<minor>`
#   image tag would move back to an older image).
# - The tag is made with git and pushed, not through `gh api` like ship_tag.sh: the notes need the
#   history anyway, and a release is cut by a person at a checkout, never by the publisher.
# - docker authenticates with gh's token through bin/_ghcr_lib.sh's per-run config, as publish.sh
#   does; `imagetools create` copies a manifest, so any host may run it (the amd64 rule is for
#   builds). Moving image tags needs gh's token to carry write:packages.
set -uo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=bin/_gate_env.sh  # gate_plan_literal, fetch_main
. "$HERE/_gate_env.sh"
# shellcheck source=bin/_ghcr_lib.sh  # DEVKIT_RELEASE_VERSION_ERE, ghcr_as_gh, ghcr_user
. "$HERE/_ghcr_lib.sh"

usage() { echo "usage: $0 <version> [<commit>] [--dry-run]" >&2; exit 2; }
refuse() { echo "release_tag: $*" >&2; exit 1; }
env_error() { echo "release_tag: $*" >&2; exit 2; }

VERSION='' COMMIT='' DRY=0 SCRATCH=''
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY=1 ;;
    -h|--help) usage ;;
    -*) echo "release_tag: unknown option $1" >&2; usage ;;
    *)
      if [ -z "$VERSION" ]; then VERSION=$1
      elif [ -z "$COMMIT" ]; then COMMIT=$1
      else usage
      fi ;;
  esac
  shift
done
[ -n "$VERSION" ] || usage
[[ "$VERSION" =~ $DEVKIT_RELEASE_VERSION_ERE ]] \
  || { echo "release_tag: version must be <major>.<minor>.<patch>, each 0-999 with no leading zero and no v (got '$VERSION')" >&2; usage; }
TAG=v$VERSION
MINOR=${VERSION%.*}
PATCH=${VERSION##*.}

for tool in git gh; do
  command -v "$tool" >/dev/null || env_error "$tool not found on PATH (brew install $tool)"
done
ROOT=$(git rev-parse --show-toplevel 2>/dev/null) || env_error "run it inside the repo's checkout"
cd "$ROOT" || env_error "cannot cd to $ROOT"
SCRATCH=$(mktemp -d "${TMPDIR:-/tmp}/release_tag.XXXXXX") || env_error "mktemp failed"
trap 'rm -rf "$SCRATCH"' EXIT

# Tags are origin's, read from a namespace of their own (see the header); a local tag never changes.
OT=refs/release-origin/tags
# Emptied first: the fetch never prunes, so a tag deleted on origin (a botched release redone)
# would otherwise linger here and read as released, resumable or the default ship.
git for-each-ref --format='delete %(refname)' "$OT" | git update-ref --stdin \
  || env_error "could not clear $OT"
fetch_main "$ROOT" "+refs/tags/*:$OT/*" || refuse "git fetch of origin main and its tags failed (above)"
git show refs/remotes/origin/main:scripts/ci/gate_plan.sh >"$SCRATCH/gate_plan.sh" 2>/dev/null \
  || env_error "origin/main has no scripts/ci/gate_plan.sh"
SLUG=$(gate_plan_literal "$SCRATCH/gate_plan.sh" GATE_SLUG)
[[ "$SLUG" =~ ^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$ ]] || env_error "origin/main's plan has no literal GATE_SLUG=owner/repo"
IMAGE=$(gate_plan_literal "$SCRATCH/gate_plan.sh" PUBLISH_IMAGE)
[ -z "$IMAGE" ] || [[ "$IMAGE" =~ ^ghcr\.io/[a-z0-9_.-]+/[a-z0-9_.-]+$ ]] \
  || env_error "PUBLISH_IMAGE=$IMAGE is not ghcr.io/<owner>/<name>"

# ships_of <commit>: its ship-* tags, newest first.
ships_of() { git for-each-ref --sort=-creatordate --format='%(refname:strip=3)' --points-at "$1" "$OT/ship-*"; }
# origin_tag_commit <tag>: the commit an origin tag names, empty when origin has none.
origin_tag_commit() { git rev-parse -q --verify "$OT/$1^{commit}" 2>/dev/null || true; }

if [ -n "$COMMIT" ]; then
  SHA=$(git rev-parse -q --verify "$COMMIT^{commit}") || refuse "unknown commit '$COMMIT'"
else
  newest=$(git for-each-ref --sort=-creatordate --count=1 --format='%(refname:strip=3)' "$OT/ship-*")
  [ -n "$newest" ] || refuse "$SLUG has no ship-* tag: nothing has shipped, so nothing can be released"
  SHA=$(origin_tag_commit "$newest")
  [ -n "$SHA" ] || refuse "cannot resolve $newest"
fi
SHA7=${SHA:0:7}
git merge-base --is-ancestor "$SHA" refs/remotes/origin/main || refuse "$SHA7 is not on origin/main; only shipped commits are released"
SHIP=$(ships_of "$SHA" | head -1)
[ -n "$SHIP" ] || refuse "$SHA7 has no ship-* tag: it never shipped, so it cannot be released (the newest shipped commit is the default)"

# RESUME=1: v<version> is already on origin at this commit (an earlier run died after the claim).
RESUME=0
existing=$(origin_tag_commit "$TAG")
if [ -n "$existing" ]; then
  [ "$existing" = "$SHA" ] || refuse "$TAG already exists at ${existing:0:7}, not $SHA7; a release is never moved (nothing was changed)"
  RESUME=1
elif git rev-parse -q --verify "refs/tags/$TAG" >/dev/null; then
  refuse "a local $TAG exists that origin lacks; delete it (git tag -d $TAG) or push it, then rerun"
fi
released=$(git for-each-ref --format='%(refname:strip=3)' --points-at "$SHA" "$OT/v*" | grep -vx "$TAG" | head -1)
[ -z "$released" ] || refuse "$SHA7 is already released as $released"
# Every release in this <major>.<minor>: a higher patch, or a lower one whose commit is not an
# ancestor of this one, would have the floating image tag move backward.
while read -r rtag; do
  [ -n "$rtag" ] || continue
  rpatch=${rtag##*.}
  if [ "$rpatch" -gt "$PATCH" ]; then
    refuse "$rtag is released; $TAG would move the $MINOR image tag backward"
  fi
  rcommit=$(origin_tag_commit "$rtag")
  if [ "$rpatch" -lt "$PATCH" ] && git merge-base --is-ancestor "$SHA" "$rcommit"; then
    refuse "$SHA7 is older than $rtag (${rcommit:0:7}); $TAG would move the $MINOR image tag backward"
  fi
done < <(git for-each-ref --format='%(refname:strip=3)' "$OT/v$MINOR.*" | grep -E "^v${MINOR//./[.]}[.][0-9]+\$" | grep -vx "$TAG")

# PREV: the origin release nearest below this commit (fewest commits between), not this version.
PREV='' PREV_COMMIT='' best=''
while read -r rtag; do
  [ -n "$rtag" ] || continue
  rcommit=$(origin_tag_commit "$rtag")
  git merge-base --is-ancestor "$rcommit" "$SHA" || continue
  [ "$rcommit" != "$SHA" ] || continue
  n=$(git rev-list --count "$rcommit..$SHA")
  if [ -z "$best" ] || [ "$n" -lt "$best" ]; then PREV=$rtag PREV_COMMIT=$rcommit best=$n; fi
done < <(git for-each-ref --format='%(refname:strip=3)' "$OT/v*" | grep -E '^v[0-9]+[.][0-9]+[.][0-9]+$')
RANGE=$SHA
# The commit, not the tag name: a local v* may be missing or differ from origin's (#517).
[ -z "$PREV" ] || RANGE=$PREV_COMMIT..$SHA
TITLES=$(git log --first-parent --format='- %s' "$RANGE") || refuse "git log $RANGE failed (above)"
COUNT=$(grep -c . <<<"$TITLES")

if [ -n "$IMAGE" ]; then
  command -v docker >/dev/null || env_error "docker not found (it moves the image tags)"
  ghcr_as_gh "$SCRATCH" || env_error "cannot set up the docker config in $SCRATCH"
  ghcr_user "$IMAGE"
  docker buildx imagetools inspect "$IMAGE:sha-$SHA7" >/dev/null 2>"$SCRATCH/inspect.err" \
    || refuse "cannot read $IMAGE:sha-$SHA7 (pruned, or gh's token lacks read:packages): $(tr '\n' ' ' <"$SCRATCH/inspect.err")"
fi

{
  echo "Shipped as \`$SHIP\` (commit $SHA)."
  [ -z "$IMAGE" ] || echo "Image: \`$IMAGE:$VERSION\`, also \`$IMAGE:$MINOR\` and \`$IMAGE:sha-$SHA7\`."
  echo
  echo "## Changes${PREV:+ since $PREV}"
  echo
  echo "$TITLES"
} >"$SCRATCH/notes.md"
printf 'Release %s\n\n%s, shipped as %s.\n' "$TAG" "$SHA" "$SHIP" >"$SCRATCH/tag-message"

echo "RELEASE plan: $TAG -> $SHA7 ($SHIP), ${IMAGE:-no image}, $COUNT commit(s)${PREV:+ since $PREV}"
echo "RELEASE notes:"
cat "$SCRATCH/notes.md"

# act <stage> <command...>: run it, or under --dry-run print it.
act() {
  local stage=$1
  shift
  if [ "$DRY" = 1 ]; then
    echo "RELEASE $stage would run: $*"
    return 0
  fi
  echo "RELEASE $stage run: $*"
  "$@"
}

if [ "$RESUME" = 1 ]; then
  echo "RELEASE tag skip: $TAG already names $SHA7 on origin (an earlier run claimed it); completing the rest"
else
  act tag git tag -a "$TAG" -F "$SCRATCH/tag-message" "$SHA" \
    || refuse "creating $TAG failed (above); nothing was changed, rerun as is"
  if ! act tag git push -q origin "refs/tags/$TAG"; then
    git tag -d "$TAG" >/dev/null
    refuse "pushing $TAG failed (above); the local tag was removed and nothing else was changed. Rerun: it completes if origin's $TAG names $SHA7 and refuses if it names another commit"
  fi
fi
if [ -n "$IMAGE" ]; then
  act image docker buildx imagetools create --tag "$IMAGE:$VERSION" --tag "$IMAGE:$MINOR" "$IMAGE:sha-$SHA7" \
    || refuse "$TAG is pushed but tagging $IMAGE:sha-$SHA7 failed (above); rerun as is, it completes the image tags and the Release"
fi
if [ "$RESUME" = 1 ] && [ "$DRY" = 0 ] && gh release view "$TAG" --repo "$SLUG" >/dev/null 2>&1; then
  echo "RELEASE release skip: the GitHub Release $TAG exists"
else
  act release gh release create "$TAG" --repo "$SLUG" --verify-tag --title "$TAG" --notes-file "$SCRATCH/notes.md" \
    || refuse "$TAG is pushed but its Release failed (above); rerun as is, or save the notes printed above to a file and run: gh release create $TAG --repo $SLUG --verify-tag --title $TAG --notes-file <file>"
fi

if [ "$DRY" = 1 ]; then echo "RELEASE $TAG $SHA7 planned"; else echo "RELEASE $TAG $SHA7 released"; fi
