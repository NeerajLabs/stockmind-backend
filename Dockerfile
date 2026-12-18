# =============================================================================
# Multi-stage production Dockerfile for StockMind Rust API (Google Cloud Run)
# =============================================================================
FROM rust:1.86-slim-bookworm AS builder

WORKDIR /app

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config libssl-dev ca-certificates && \
    rm -rf /var/lib/apt/lists/*

COPY Cargo.toml Cargo.lock* ./
COPY crates ./crates
COPY services ./services

RUN cargo build --release --bin rust-api

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libssl3 && \
    rm -rf /var/lib/apt/lists/* && \
    useradd --system --uid 10001 --create-home appuser

WORKDIR /app
COPY --from=builder /app/target/release/rust-api /usr/local/bin/rust-api

USER appuser
ENV HOST=0.0.0.0
ENV PORT=8080
EXPOSE 8080

CMD ["rust-api"]
