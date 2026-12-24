# The API (api/): one program, SQLite linked in. The web app is not in the image: built on the developer's machine
# (scripts/deploy.ts), it is mounted from the server's repository (compose.yaml).
# Compiled by the machine that builds, for the one the image is for: an emulated compiler takes ten times as long.
FROM --platform=$BUILDPLATFORM rust:1.100-slim-bookworm AS backend
ARG TARGETARCH
# The C compiler (SQLite's and aws-lc's) and the linker of that architecture; the image's own when it is the same.
RUN case "$TARGETARCH" in arm64) arch=aarch64 ;; amd64) arch=x86_64 ;; *) echo "No build for $TARGETARCH" >&2; exit 1 ;; esac \
    && echo $arch-unknown-linux-gnu > /target \
    && if [ $arch != "$(uname -m)" ]; then \
        apt-get update && apt-get install -y --no-install-recommends "gcc-$(echo $arch | tr _ -)-linux-gnu" "libc6-dev-$TARGETARCH-cross" \
        && rm -rf /var/lib/apt/lists/* && rustup target add $arch-unknown-linux-gnu; \
    fi
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc
WORKDIR /app/api
COPY data /app/data
COPY api ./
# compose.dev.yaml adds `seed` (development data); production builds keep none.
ARG FEATURES=""
# The crates and what they compile to outlive the image (BuildKit cache mounts): a change to the API recompiles its own
# package, never SQLite. Cargo tells a change by the files' dates, here the commit's: one older than the last build (a
# branch merged later, a step back) would ship that build's program again without `touch`.
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked --mount=type=cache,target=/app/api/target,sharing=locked \
    touch src/main.rs && cargo build --release --locked --target "$(cat /target)" --features "$FEATURES" \
    && cp "target/$(cat /target)/release/cubix-api" /cubix-api

# The Debian of the image above: the same C library. The certificate authorities are in the program; curl asks after its health.
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 1000 --create-home cubix \
    && mkdir -p /var/lib/cubix && chown cubix:cubix /var/lib/cubix
WORKDIR /app
ENV CUBIX_HOST=0.0.0.0 PORT=3000 CUBIX_DB=/var/lib/cubix/cubix.db CUBIX_WEB_DIR=/app/dist/web
COPY --from=backend /cubix-api /usr/local/bin/cubix-api
# The build number identifies the commit: scripts/deploy.ts passes it with the commit
# (build arguments), rather than the image reading a copy of the repository's history. The server
# loads /app/.env at start-up; written last, a new number recompiles nothing.
ARG CUBIX_BUILD_NUMBER=0
ARG CUBIX_COMMIT=
RUN printf 'CUBIX_BUILD_NUMBER=%s\nCUBIX_COMMIT=%s\n' "$CUBIX_BUILD_NUMBER" "$CUBIX_COMMIT" > /app/.env && cat /app/.env
USER cubix
EXPOSE 3000
CMD ["cubix-api"]
