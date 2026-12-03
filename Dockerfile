FROM node:24-slim AS web
WORKDIR /web
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
# src/test/contract.ts 以相對路徑 import 後端的 OpenAPI 快照（../../../docs/api/openapi.json），
# 而 tsconfig.app.json 涵蓋整個 src，tsc -b 會去解析它；不放進來建置就失敗。
COPY docs/api/openapi.json /docs/api/openapi.json
# 文字類產物預先壓成 .gz（保留原檔）：後端在瀏覽器接受 gzip 時直接送 .gz，執行期不必壓縮。
# 字型（woff2）本身已壓縮，不處理
# 最後一步把權限統一成目錄 755、檔案 644：後端以非 root 的 socrates 執行，讀不到 root 專屬（0600）的檔案時，
# 靜態檔服務會把「讀不到」當成「找不到」而退回 index.html。public/ 的檔案（favicon、語音的 AudioWorklet 腳本）
# 在建置時沿用來源檔的權限，而來源檔的權限取決於建置主機的 umask（部署腳本用 umask 077 做 git checkout，
# 結果是 0600），語音因此載入失敗（2026-11-20）。不要依賴主機的權限。
RUN npm run build \
    && find dist -type f \( -name '*.js' -o -name '*.css' -o -name '*.html' -o -name '*.svg' \) -exec gzip -9 -k {} + \
    && chmod -R u=rwX,go=rX dist

FROM rust:1-slim-bookworm AS api
WORKDIR /api
# 映像已內建 Rust；不複製 rust-toolchain.toml，免得 rustup 在容器內重新下載工具鏈
COPY backend/Cargo.toml backend/Cargo.lock ./
# 先用空殼原始碼編譯依賴，讓這一層在 Cargo.toml／Cargo.lock 沒變時可被快取
RUN mkdir src \
    && echo "fn main() {}" > src/main.rs \
    && touch src/lib.rs \
    && cargo build --release --locked \
    && rm -rf src
COPY backend/src ./src
COPY backend/migrations ./migrations
# 論證樹的提示與輸出 schema 以 include_str!("../eval/main_argument_tree/…") 編進執行檔
COPY backend/eval/main_argument_tree ./eval/main_argument_tree
# 確保 cargo 重新編譯真正的原始碼，而非沿用空殼的產物
RUN touch src/main.rs src/lib.rs && cargo build --release --locked

FROM debian:bookworm-slim
# 從 PyPI 官方 wheel 取出 libonnxruntime.so（microsoft/onnxruntime GitHub releases 曾因下架回 404，
# PyPI wheel 具固定 SHA256 校驗且相容 Debian bookworm glibc 2.36）。
ARG ORT_VERSION=1.24.4
ARG ORT_WHEEL_URL=https://files.pythonhosted.org/packages/6d/ab/5b68110e0460d73fad814d5bd11c7b1ddcce5c37b10177eb264d6a36e331/onnxruntime-1.24.4-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl
ARG ORT_WHEEL_SHA256=0d640eb9f3782689b55cfa715094474cd5662f2f137be6a6f847a594b6e9705c
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libstdc++6 curl unzip \
    && curl -fsSL "${ORT_WHEEL_URL}" -o /tmp/ort.whl \
    && echo "${ORT_WHEEL_SHA256}  /tmp/ort.whl" | sha256sum -c - \
    && unzip -j /tmp/ort.whl \
       "onnxruntime/capi/libonnxruntime.so.${ORT_VERSION}" \
       "onnxruntime/capi/libonnxruntime_providers_shared.so" \
       -d /usr/local/lib \
    && chmod 0644 "/usr/local/lib/libonnxruntime.so.${ORT_VERSION}" /usr/local/lib/libonnxruntime_providers_shared.so \
    && ln -sf "/usr/local/lib/libonnxruntime.so.${ORT_VERSION}" /usr/local/lib/libonnxruntime.so.1 \
    && ln -sf "/usr/local/lib/libonnxruntime.so.${ORT_VERSION}" /usr/local/lib/libonnxruntime.so \
    && ldconfig \
    && rm -f /tmp/ort.whl \
    && apt-get purge -y --auto-remove curl unzip \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home socrates
COPY --from=api /api/target/release/socrates-chat-backend /usr/local/bin/socrates-chat-backend
COPY --from=web /web/dist /app/dist
USER socrates
ENV LISTEN_ADDR=0.0.0.0:3000 FRONTEND_DIR=/app/dist ORT_DYLIB_PATH=/usr/local/lib/libonnxruntime.so
EXPOSE 3000
CMD ["socrates-chat-backend"]
