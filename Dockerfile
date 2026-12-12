# ---------- build ----------
# the same Debian as the runtime below, so the binary needs no newer glibc than it has
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY proto proto
COPY server server
COPY examples/bots/s2m.py examples/bots/s2m.py
# only the server is built here: drop the other workspace members, whatever they are
RUN sed -i 's/^members = .*/members = ["proto", "server"]/' Cargo.toml \
 && cargo build --release -p speak2much-server

# ---------- runtime ----------
FROM debian:bookworm-slim
# ffmpeg + yt-dlp (with deno, which YouTube needs now) for music in panel bots;
# python3 + venv + git for code bots. yt-dlp updates itself once a day.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ffmpeg python3 python3-venv ca-certificates git \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -r -u 10001 s2m && mkdir -p /data && chown s2m /data \
 && python3 -m venv /opt/s2m-tools \
 && /opt/s2m-tools/bin/pip install --no-cache-dir "yt-dlp[default]" deno \
 && chown -R s2m /opt/s2m-tools
ENV PATH=/opt/s2m-tools/bin:$PATH
COPY --from=build /src/target/release/speak2much-server /usr/local/bin/speak2much-server
USER s2m
ENV S2M_DATA=/data S2M_PORT=9987 RUST_LOG=info
VOLUME ["/data"]
EXPOSE 9987/tcp 9987/udp 8080/tcp
ENTRYPOINT ["/usr/local/bin/speak2much-server"]
