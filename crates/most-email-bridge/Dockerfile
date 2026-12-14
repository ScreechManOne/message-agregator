# Image of the e-mail bridge. Build context is the repository root:
#   docker build -f crates/most-email-bridge/Dockerfile -t most-email-bridge .
# deploy/docker-compose.yml does exactly this.

FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
# The workspace also holds the desktop app, which needs GTK and is not part of this image:
# build only the crates this service depends on.
RUN sed -i 's|^members = .*|members = ["crates/most-email-bridge", "crates/connector-email", "crates/most-analytics", "crates/most-connector", "crates/most-types"]|' Cargo.toml
# A server image does not need the size-optimised, link-time-optimised release profile of
# the desktop app, which would take much longer and much more memory to build.
ENV CARGO_PROFILE_RELEASE_LTO=off \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
    CARGO_PROFILE_RELEASE_OPT_LEVEL=2 \
    CARGO_PROFILE_RELEASE_PANIC=unwind \
    CARGO_PROFILE_RELEASE_STRIP=true
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release -p most-email-bridge \
    && cp target/release/most-email-bridge /most-email-bridge

FROM debian:bookworm-slim
# System root certificates for TLS to mail servers, taken from the build image so that this
# stage needs no package manager and no network.
COPY --from=build /etc/ssl/certs /etc/ssl/certs
RUN useradd --system --no-create-home --uid 10001 bridge
COPY --from=build /most-email-bridge /usr/local/bin/most-email-bridge
USER bridge
ENV MOST_EMAIL_LISTEN=0.0.0.0:29336
EXPOSE 29336
HEALTHCHECK --interval=10s --timeout=5s --start-period=15s --retries=12 \
    CMD ["most-email-bridge", "--healthcheck"]
ENTRYPOINT ["most-email-bridge"]
