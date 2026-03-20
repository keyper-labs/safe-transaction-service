# Stage 1: Build
FROM rust:1.87-bookworm AS builder
WORKDIR /app

# Copy workspace manifests first (for layer caching)
COPY Cargo.toml Cargo.lock ./
COPY crates/common/Cargo.toml crates/common/Cargo.toml
COPY crates/indexer/Cargo.toml crates/indexer/Cargo.toml
COPY crates/api/Cargo.toml crates/api/Cargo.toml
COPY crates/worker/Cargo.toml crates/worker/Cargo.toml
# External crate vendored at build time (see Makefile vendor target)
COPY vendor/safe-protocol/Cargo.toml vendor/safe-protocol/Cargo.toml

# Stub sources for dependency caching (no brace expansion — /bin/sh)
RUN mkdir -p crates/common/src crates/indexer/src crates/api/src crates/worker/src vendor/safe-protocol/src && \
    printf 'fn main() {}' > crates/api/src/main.rs && \
    printf 'fn main() {}' > crates/worker/src/main.rs && \
    touch crates/common/src/lib.rs crates/indexer/src/lib.rs vendor/safe-protocol/src/lib.rs

# Override git dependency with vendored path for Docker builds
# (avoids needing git/network access during cargo fetch)
RUN mkdir -p .cargo && printf '[patch."ssh://git@github.com/keyper-labs/safe-eth-rs"]\nsafe-protocol = { path = "vendor/safe-protocol" }\n' > .cargo/config.toml

RUN cargo fetch

# Copy real sources and build both binaries
COPY . .
RUN cargo build --release -p api -p worker

# Stage 2: Runtime
FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends libssl3 ca-certificates && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/api /usr/local/bin/api
COPY --from=builder /app/target/release/worker /usr/local/bin/worker
COPY --from=builder /app/migrations /app/migrations
COPY --from=builder /app/scripts /app/scripts

# Install psql for running plain SQL migrations
RUN apt-get update && \
    apt-get install -y --no-install-recommends postgresql-client curl && \
    rm -rf /var/lib/apt/lists/*

EXPOSE 8000
ENV PORT=8000

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD curl -f http://localhost:${PORT}/check/ || exit 1

CMD ["api"]
