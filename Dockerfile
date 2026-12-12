# Stage 1: Build compiled frontend static assets
FROM node:lts-slim AS frontend-builder

WORKDIR /app/apps/frontend

COPY apps/frontend/package.json apps/frontend/package-lock.json ./
RUN npm ci

COPY apps/frontend/tsconfig.json ./
COPY apps/frontend/public ./public
COPY apps/frontend/scripts ./scripts
COPY apps/frontend/src ./src

RUN npm run build

# Stage 2: Build release Rust binary (offline, no database required)
FROM rust:1-bookworm AS backend-builder

WORKDIR /app/apps/backend

COPY apps/backend/Cargo.toml apps/backend/Cargo.lock ./
COPY apps/backend/migrations ./migrations
COPY apps/backend/src ./src

RUN cargo build --release --locked

# Stage 3: Minimal runtime image
FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --uid 10001 app

WORKDIR /app

COPY --from=backend-builder /app/apps/backend/target/release/spotify-adviento /usr/local/bin/spotify-adviento
COPY --from=frontend-builder /app/apps/frontend/dist /app/static

RUN chown -R app:app /app

USER app

ENV BIND_ADDR=0.0.0.0:3000 \
    STATIC_DIR=/app/static \
    RUST_LOG=info

EXPOSE 3000

HEALTHCHECK --interval=10s --timeout=5s --start-period=10s --retries=5 \
    CMD curl -fsS http://localhost:3000/api/health || exit 1

CMD ["spotify-adviento"]
