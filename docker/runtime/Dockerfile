# The base image of the Docker runtime: the runner, Herdr, git and a user, and no agent program.
# One `docker build` from the root of this source tree, so that the runner is of the same
# version as zuisd (@ref DOCKER-1):
#
#   docker build -f docker/runtime/Dockerfile -t zuis-runtime-base:<version> .
#
# zuis publishes no image. You write your own Dockerfile FROM this one, install the agent
# program in it, and set ZUIS_DOCKER_IMAGE to that image. Build both again after an upgrade.

ARG RUST_VERSION=1.98.0

FROM rust:${RUST_VERSION}-slim-bookworm AS build
ARG CARGO_BUILD_JOBS=4
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p zuis-runner -p zuis-cli

FROM debian:bookworm-slim

# Herdr: a pinned release, checked against the sha256 that its release manifest publishes.
ARG HERDR_VERSION=0.9.5
ARG HERDR_SHA256_X86_64=14d9e8bc8b4a9e0118d77c32266f76d461f09b40342eb23752960bd89f59929d
ARG HERDR_SHA256_AARCH64=17d7536f2da50859523680ef279dffcac8e4a235f4e46fe8da6c2ec44141897c
# The user of the agent. A number, so that zuisd knows the uid before any container exists.
ARG ZUIS_UID=1000

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl git bash \
 && rm -rf /var/lib/apt/lists/*

RUN set -eu; \
    case "$(uname -m)" in \
      x86_64)  arch=x86_64;  sum="${HERDR_SHA256_X86_64}" ;; \
      aarch64) arch=aarch64; sum="${HERDR_SHA256_AARCH64}" ;; \
      *) echo "unsupported architecture" >&2; exit 1 ;; \
    esac; \
    curl -fsSL -o /usr/local/bin/herdr \
      "https://github.com/herdrdev/herdr/releases/download/v${HERDR_VERSION}/herdr-linux-${arch}"; \
    echo "${sum}  /usr/local/bin/herdr" | sha256sum -c -; \
    chmod 0755 /usr/local/bin/herdr

COPY --from=build /src/target/release/zuis-runner /usr/local/bin/zuis-runner
COPY --from=build /src/target/release/zuis /usr/local/bin/zuis

RUN useradd --uid "${ZUIS_UID}" --user-group --create-home --home-dir /home/zuis --shell /bin/bash zuis
USER ${ZUIS_UID}:${ZUIS_UID}
# Where a user's own install puts an agent program. The home is the bot's volume: what the
# image keeps there is copied into a new volume at its first start and stays in it.
ENV HOME=/home/zuis \
    ZUIS_HOME=/home/zuis/.zuis \
    PATH=/home/zuis/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
WORKDIR /home/zuis
ENTRYPOINT ["/usr/local/bin/zuis-runner"]
