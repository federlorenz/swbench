# The workbench server. Build it from the top of the repository:
#   docker build -f server/Dockerfile -t workbench-server .
FROM rust:1-bookworm AS build
WORKDIR /build
COPY . .
# The cache keeps the libraries between builds, so that an update compiles only
# what changed. It is not part of the image, hence the copy out of it.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release -p workbench-server \
    && cp target/release/workbench-server /workbench-server

FROM debian:bookworm-slim
# The server needs no rights of its own, so it runs as nobody in particular.
USER 10001:10001
COPY --from=build /workbench-server /usr/local/bin/workbench-server
ENV WORKBENCH_LISTEN=0.0.0.0:8080
EXPOSE 8080
CMD ["workbench-server"]
