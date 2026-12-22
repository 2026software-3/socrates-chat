# 預設是 CPU 版；NVIDIA GPU 版用 build arg WHISPER_GPU=1（加裝 cuBLAS、cuDNN 9），搭配 docker-compose.whisper-gpu.yml。
FROM python:3.12-slim

ARG WHISPER_GPU=0
ENV PIP_NO_CACHE_DIR=1 PYTHONUNBUFFERED=1
RUN pip install faster-whisper fastapi uvicorn python-multipart nvidia-ml-py "av>=14,<16" opencc-python-reimplemented
RUN if [ "$WHISPER_GPU" = "1" ]; then pip install nvidia-cublas-cu12 nvidia-cudnn-cu12; fi

# 模型與編譯快取放 /cache（掛 volume）；先建好目錄並給 app，新的 volume 才會沿用這個擁有者。
# 既有 volume 由 root 建立時要先改擁有者，見 docs/ops/operations.md「語音服務的快取目錄」。
ENV XDG_CACHE_HOME=/cache HF_HOME=/cache/huggingface
RUN useradd --uid 1000 --create-home app \
    && install -d -o app -g app /cache /cache/huggingface

WORKDIR /app
# 不沿用來源檔的權限：建置主機的 umask 可能讓檔案變成 0600，app 就讀不到
COPY --chmod=0755 scripts/whisper-server.py scripts/whisper_text.py scripts/whisper_echo.py /app/
USER app
HEALTHCHECK --interval=10s --timeout=5s --retries=30 --start-period=60s \
    CMD ["python", "-c", "import os, urllib.request as u; u.urlopen(f\"http://127.0.0.1:{os.environ.get('WHISPER_PORT', '8000')}/openapi.json\", timeout=3)"]
CMD ["python", "whisper-server.py"]
