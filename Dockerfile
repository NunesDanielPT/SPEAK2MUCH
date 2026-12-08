# ---------- build ----------
FROM rust:1-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY proto proto
COPY server server
# the workspace includes the client; the container only builds proto + server
RUN sed -i 's/members = \["proto", "server", "client"\]/members = ["proto", "server"]/' Cargo.toml \
 && cargo build --release -p speak2much-server

# ---------- runtime ----------
FROM debian:bookworm-slim
RUN useradd -r -u 10001 s2m && mkdir -p /data && chown s2m /data
COPY --from=build /src/target/release/speak2much-server /usr/local/bin/speak2much-server
USER s2m
ENV S2M_DATA=/data S2M_PORT=9987 RUST_LOG=info
VOLUME ["/data"]
EXPOSE 9987/tcp 9987/udp
ENTRYPOINT ["/usr/local/bin/speak2much-server"]
