---
title: The image
status: active
follows: [PRN-12]
---

zuis publishes no image, and installs no agent program in one. `docker/runtime/Dockerfile` is in
the repository, and the user builds the base image from it with one `docker build`. The user then
writes a Dockerfile `FROM` the base image that installs the agent programs they use, and sets
`ZUIS_DOCKER_IMAGE` to the image it builds.

- zuis has no default image. Until `ZUIS_DOCKER_IMAGE` is set, the Docker runtime is unavailable,
  and `GET /v1/runtimes` says why (`DOCKER-1`).
- A start whose agent command is not in the image fails with an error that names the program and
  the image (`CORE-6`).
- The node accepts only a runner of its own version (`RUNNER-1`), so both images are built again
  after an upgrade.
- The base image has `zuis-runner` as its entry point, `zuis` and Herdr, and a user that is not
  root, given by number, whose home folder is its `HOME`. The Dockerfile says the rest.
- The base image is built from the source tree of the same zuis version, and tagged
  `zuis-runtime-base:<version>`.
