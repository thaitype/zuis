# The image of the Docker tests: the base image with a fake agent program in the place where a
# user's own install puts the real one (the home's .local/bin), since a real one needs a
# sign-in. Built after the base image:
#
#   docker build -f docker/runtime/Dockerfile -t zuis-test-runtime-base:<version> .
#   docker build -f docker/runtime/test/Dockerfile \
#     --build-arg BASE=zuis-test-runtime-base:<version> -t zuis-test-runtime:<version> .
#
# The base image itself, tagged zuis-test-..., is the image with no agent in it.
ARG BASE
FROM ${BASE}
USER root
RUN apt-get update && apt-get install -y --no-install-recommends python3 \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /home/zuis/.local/bin && chown -R 1000:1000 /home/zuis/.local
COPY --chown=1000:1000 --chmod=0755 docker/runtime/test/fake-claude.py /home/zuis/.local/bin/claude
USER 1000:1000
