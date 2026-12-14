# Most API server. Build context is the repository root:
#   docker build -f crates/most-api/Dockerfile -t most-api .
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# The desktop shell is a workspace member but not part of this image.
COPY apps/desktop/src-tauri/Cargo.toml ./apps/desktop/src-tauri/Cargo.toml
RUN mkdir -p apps/desktop/src-tauri/src && echo "" > apps/desktop/src-tauri/src/lib.rs \
    && cargo build --release --locked -p most-api

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home most
COPY --from=build /src/target/release/most-api /usr/local/bin/most-api
USER most
ENV MOST_API_ADDR=0.0.0.0:8080
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/most-api"]
