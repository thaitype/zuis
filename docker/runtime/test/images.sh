#!/usr/bin/env bash
# Builds and removes the images of the tests that run with ZUIS_TEST_DOCKER=1. Every name starts
# with zuis-test-. Run it from the root of the source tree.
#
#   docker/runtime/test/images.sh build    # base, test image, the same with a named USER, and the two "gap" images
#   docker/runtime/test/images.sh env      # the variables the tests read
#   docker/runtime/test/images.sh remove   # removes these images (and nothing else)
#
# The gap images are built from the committed HEAD (git archive), the others from the working
# tree. The base images (rust, debian) must already be on the host: this script pulls nothing itself,
# though `docker build` pulls a missing base. Set CARGO_BUILD_JOBS to limit the build (default 4).
set -euo pipefail

TAG="${ZUIS_TEST_TAG:-1}"
JOBS="${CARGO_BUILD_JOBS:-4}"
BASE="zuis-test-base:$TAG"
IMAGE="zuis-test-runtime:$TAG"
GAP_BASE="zuis-test-base-gap:$TAG"
GAP_IMAGE="zuis-test-runtime-gap:$TAG"
NAMED_IMAGE="zuis-test-runtime-named:$TAG"

case "${1:-}" in
  build)
    docker build --build-arg "CARGO_BUILD_JOBS=$JOBS" -f docker/runtime/Dockerfile -t "$BASE" .
    docker build -f docker/runtime/test/Dockerfile --build-arg "BASE=$BASE" -t "$IMAGE" .
    # The same image with its USER given by name.
    docker build -f docker/runtime/test/Dockerfile.named --build-arg "BASE=$IMAGE" -t "$NAMED_IMAGE" .
    # The same source with another version number: its runner is refused by the node.
    ctx="$(mktemp -d)"
    trap 'rm -rf "${ctx:?}"' EXIT
    git archive HEAD | tar -x -C "$ctx"
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
    gap="${version}-gap"
    sed -i -e "/^version = /s/\"$version\"/\"$gap\"/" -e "/zuis-.*version = /s/\"$version\"/\"$gap\"/" "$ctx/Cargo.toml"
    sed -i "/^name = \"zuis/{n;s/\"$version\"/\"$gap\"/}" "$ctx/Cargo.lock"
    (cd "$ctx" &&
      docker build --build-arg "CARGO_BUILD_JOBS=$JOBS" -f docker/runtime/Dockerfile -t "$GAP_BASE" . &&
      docker build -f docker/runtime/test/Dockerfile --build-arg "BASE=$GAP_BASE" -t "$GAP_IMAGE" .)
    ;;
  env)
    echo "ZUIS_TEST_DOCKER=1 ZUIS_TEST_IMAGE=$IMAGE ZUIS_TEST_BASE=$BASE ZUIS_TEST_GAP_IMAGE=$GAP_IMAGE ZUIS_TEST_NAMED_IMAGE=$NAMED_IMAGE"
    ;;
  remove)
    docker rmi "$GAP_IMAGE" "$GAP_BASE" "$NAMED_IMAGE" "$IMAGE" "$BASE"
    ;;
  *)
    echo "usage: $0 build|env|remove" >&2
    exit 2
    ;;
esac
