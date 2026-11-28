# shellcheck shell=bash
# What publish.sh, registry_prune.sh and release_tag.sh share about GHCR: how docker
# authenticates to it, and which image tags name a release.
#
# DEVKIT_RELEASE_TAG_ERE: an image tag release_tag.sh adds to a shipped image, `<major>.<minor>.<patch>`
#   or `<major>.<minor>`, each part 0-999 with no leading zero. registry_prune.sh never deletes a
#   version carrying one. Deliberately not "any tag but sha-*": a finplat date tag
#   (`20261002.0200`) must still age out, and its 8-digit or zero-led parts are what keep it
#   outside this pattern. No `v`: the `v` is the git tag's alone (v0.1.0), never the image's.
#   `[.]`, not `\.`: awk -v unescapes its value, and gawk turns `\.` into `.` (any character).
# DEVKIT_RELEASE_VERSION_ERE: the version release_tag.sh takes, always all three parts.
# shellcheck disable=SC2034  # read by the scripts that source this
DEVKIT_RELEASE_TAG_ERE='^(0|[1-9][0-9]?[0-9]?)[.](0|[1-9][0-9]?[0-9]?)([.](0|[1-9][0-9]?[0-9]?))?$'
# shellcheck disable=SC2034  # likewise
DEVKIT_RELEASE_VERSION_ERE='^(0|[1-9][0-9]?[0-9]?)[.](0|[1-9][0-9]?[0-9]?)[.](0|[1-9][0-9]?[0-9]?)$'

DEVKIT_GHCR_LIB_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)

# ghcr_as_gh <scratch dir>: every later docker call in this process runs with a docker config
# private to the run whose only content routes ghcr.io to docker_credential_gh.sh, which answers
# with gh's current token. No token is written anywhere, and the host's ~/.docker/config.json is
# never read: on 2026-10-29 its month-old login still pushed to existing packages but was denied
# creating kitchen's first one. Call it before the first docker call, so every call sees the same
# (default) context. Returns 1 when the dir cannot be set up.
ghcr_as_gh() {
  export DOCKER_CONFIG=$1/docker
  mkdir -p "$DOCKER_CONFIG" "$1/bin" || return 1
  echo '{"credHelpers":{"ghcr.io":"devkit-gh"}}' >"$DOCKER_CONFIG/config.json" || return 1
  ln -s "$DEVKIT_GHCR_LIB_DIR/docker_credential_gh.sh" "$1/bin/docker-credential-devkit-gh" || return 1
  PATH=$1/bin:$PATH
}

# ghcr_user <ghcr.io/owner/name>: the credential helper's Username, the image's owner, which is the
# account gh's token is issued to.
ghcr_user() { local owner=${1#ghcr.io/}; export DEVKIT_GHCR_USER=${owner%%/*}; }
