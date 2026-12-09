# Toybox server image, built from the signed GitHub release (Linux x86-64 or
# ARM64, picked from the machine that builds it). The release's minisign
# signature is checked before the program goes into the image.
#
#   docker build --build-arg TOYBOX_VERSION=0.8.0 -t toybox-server deploy/docker
#
# Everything the server keeps is under /data (server.json, tokens, cache,
# uploads) and /data/library (the assets and the library database). See
# deploy/docker/README.md.
FROM ubuntu:24.04 AS fetch
ARG TOYBOX_VERSION=0.8.0
ARG RELEASE_REPO=dustinlacewell/toybox
# Same key as deploy/install.sh (RELEASE_PUBKEY) and tauri.conf.json.
ARG RELEASE_PUBKEY=dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEIxMjJDN0RBNkVCMDAwOEUKUldTT0FMQnUyc2Npc2REcGVhczJ4VmFGM0dSVTdKZjcxMlRRem94eExSSUd1MnpNSXdvS0lmTjAK
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl minisign \
 && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    case "$(uname -m)" in \
      x86_64) target=x86_64-unknown-linux-gnu ;; \
      aarch64) target=aarch64-unknown-linux-gnu ;; \
      *) echo "no Toybox release for $(uname -m)"; exit 1 ;; \
    esac; \
    asset="toybox-server-$target"; \
    base="https://github.com/$RELEASE_REPO/releases/download/v$TOYBOX_VERSION"; \
    cd /tmp; \
    curl -fsSLo "$asset" "$base/$asset"; \
    curl -fsSLo "$asset.sig" "$base/$asset.sig"; \
    printf '%s' "$RELEASE_PUBKEY" | base64 -d > release.pub; \
    base64 -d < "$asset.sig" > "$asset.minisig"; \
    minisign -V -p release.pub -x "$asset.minisig" -m "$asset"; \
    install -m 0755 "$asset" /usr/local/bin/toybox-server; \
    /usr/local/bin/toybox-server --version

FROM ubuntu:24.04
ARG TOYBOX_VERSION=0.8.0
LABEL org.opencontainers.image.title="Toybox server" \
      org.opencontainers.image.source="https://github.com/dustinlacewell/toybox" \
      org.opencontainers.image.version="$TOYBOX_VERSION"
# curl is for the health check only.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
COPY --from=fetch /usr/local/bin/toybox-server /usr/local/bin/toybox-server
# Runs as an unprivileged user by default; pass --user / `user:` to match the
# owner of the folders you mount (for example 99:100 on Unraid).
RUN useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin toybox \
 && mkdir -p /data/library \
 && chown -R toybox /data
USER toybox
ENV TOYBOX_DATA=/data \
    TOYBOX_LISTEN=0.0.0.0:8787
VOLUME /data
EXPOSE 8787
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
  CMD curl -fsS http://127.0.0.1:8787/api/v1/health || exit 1
# Upgrades come from a new image (a new TOYBOX_VERSION), never `toybox-server update`:
# the container's program is replaced along with the image.
CMD ["toybox-server", "serve"]
