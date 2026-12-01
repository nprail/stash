# Build from source. Multi-arch:  docker buildx build --platform linux/amd64,linux/arm64 -f deploy/Dockerfile -t stash .
# Ubuntu 24.04 (GCC 13, glibc 2.39): the prebuilt ONNX Runtime needs that libstdc++. (Release images use deploy/Dockerfile.release.)
FROM node:22-slim AS web
WORKDIR /web
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM ubuntu:24.04 AS build
RUN apt-get update && apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
ENV PATH=/root/.cargo/bin:$PATH
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY --from=web /web/dist ./web/dist
RUN cargo build --release && cp target/release/stash /stash

FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg tesseract-ocr poppler-utils ca-certificates libstdc++6 wget \
 && rm -rf /var/lib/apt/lists/* \
 && useradd -u 1001 -m stash && mkdir -p /data /config && chown stash /config
COPY --from=build /stash /usr/local/bin/stash
USER stash
ENV STASH_ROOT=/data STASH_CONFIG_DIR=/config STASH_LISTEN=0.0.0.0:8080
VOLUME ["/config"]
EXPOSE 8080
HEALTHCHECK CMD wget -qO- http://127.0.0.1:8080/health || exit 1
ENTRYPOINT ["stash"]
