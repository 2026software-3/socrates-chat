# Standalone Kokoro trilingual TTS image for Intel Arc / iGPU (XPU, zero sglang-omni).
# 以非 root 執行：除了 --device /dev/dri，還要 --group-add <主機 render 群組的 gid>（getent group render）才開得了 renderD*。
FROM python:3.12-slim

ENV DEBIAN_FRONTEND=noninteractive PIP_NO_CACHE_DIR=1 PYTHONUNBUFFERED=1
RUN apt-get update \
    && apt-get install -y --no-install-recommends espeak-ng ffmpeg libsndfile1 libgomp1 ca-certificates \
    && rm -rf /var/lib/apt/lists/*

RUN pip install --index-url https://download.pytorch.org/whl/xpu torch \
    && pip install \
    'kokoro==0.9.4' \
    'misaki[zh,en]==0.9.4' \
    opencc-python-reimplemented \
    fastapi \
    uvicorn \
    numpy \
    pydantic
# misaki 找不到這個模型時會在執行期用 pip 安裝；非 root 寫不進 site-packages，所以建置時就裝好。
RUN python -m spacy download en_core_web_sm

# 模型與編譯快取放 /cache（掛 volume）；先建好目錄並給 app，新的 volume 才會沿用這個擁有者。
# 既有 volume 由 root 建立時要先改擁有者，見 docs/ops/operations.md「語音服務的快取目錄」。
ENV XDG_CACHE_HOME=/cache HF_HOME=/cache/huggingface
RUN useradd --uid 1000 --create-home app \
    && install -d -o app -g app /cache /cache/huggingface

ENV KOKORO_DEVICE=xpu
WORKDIR /app
# 不沿用來源檔的權限：建置主機的 umask 可能讓檔案變成 0600，app 就讀不到
COPY --chmod=0755 docker/cascade/kokoro_server.py docker/cascade/entrypoint.sh /app/
USER app
HEALTHCHECK --interval=10s --timeout=5s --retries=30 --start-period=240s \
    CMD ["python3", "-c", "import urllib.request as u; u.urlopen('http://127.0.0.1:8100/health', timeout=3)"]
ENTRYPOINT ["/app/entrypoint.sh"]
CMD ["tts"]
