# Stage 1: Build
FROM rust:1.81-bookworm AS builder
WORKDIR /app

# Copy workspace manifests first (for layer caching)
COPY Cargo.toml Cargo.lock ./
COPY crates/common/Cargo.toml crates/common/Cargo.toml
COPY crates/safe-protocol/Cargo.toml crates/safe-protocol/Cargo.toml
COPY crates/indexer/Cargo.toml crates/indexer/Cargo.toml
COPY crates/api/Cargo.toml crates/api/Cargo.toml

# Stub sources for dependency caching
RUN mkdir -p crates/{common,safe-protocol,indexer,api}/src && \
    printf 'fn main() {}' > crates/api/src/main.rs && \
    touch crates/{common,safe-protocol,indexer}/src/lib.rs

RUN cargo fetch

# Copy real sources and build
COPY . .
RUN cargo build --release -p api

# Stage 2: Runtime
FROM debian:bookworm-slim
RUN apt-get update && \
    apt-get install -y --no-install-recommends libssl3 ca-certificates && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /app/target/release/api /usr/local/bin/api

EXPOSE 8000
ENV PORT=8000
CMD ["api"]
