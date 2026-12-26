# cascade 的 TTS（Intel iGPU 版）：Kokoro-82M 跑在 PyTorch XPU，服務程式與 NVIDIA 版共用 docker/cascade/kokoro_server.py，
# 以 KOKORO_DEVICE=xpu 選裝置。容器要掛 /dev/dri，並以 group_add 加入主機的 render 群組。
# 基底與主機同為 Ubuntu 26.04（Level Zero GPU 驅動版本要和主機核心驅動相容）。映像約 8 GB，主因是 XPU 版 torch。
# 模型權重不放進映像：HF 快取以 volume 掛入。
FROM ubuntu:26.04

ENV DEBIAN_FRONTEND=noninteractive PYTHONUNBUFFERED=1 PIP_NO_CACHE_DIR=1 UV_PYTHON_INSTALL_DIR=/opt/python UV_LINK_MODE=copy \
    KOKORO_DEVICE=xpu SYCL_CACHE_PERSISTENT=1
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates python3-pip libze1 libze-intel-gpu1 intel-opencl-icd libsndfile1 ffmpeg espeak-ng \
    && rm -rf /var/lib/apt/lists/*

# kokoro 0.9.4 要求 Python <3.13，系統是 3.14，所以用 uv 取得 3.12。
RUN pip install --break-system-packages uv && uv venv --python 3.12 /opt/venv
ENV VIRTUAL_ENV=/opt/venv PATH=/opt/venv/bin:$PATH
RUN uv pip install --no-cache torch==2.15.0 --index-url https://download.pytorch.org/whl/xpu
RUN uv pip install --no-cache 'kokoro==0.9.4' 'misaki[en,zh]==0.9.4' opencc-python-reimplemented fastapi==0.163.1 uvicorn==0.54.0 pydantic==2.14.3
# misaki 找不到這個模型時會在執行期安裝；非 root 寫不進 /opt/venv，所以建置時就裝好。
RUN uv pip install --no-cache https://github.com/explosion/spacy-models/releases/download/en_core_web_sm-3.8.0/en_core_web_sm-3.8.0-py3-none-any.whl

# 以非 root 的 app（UID 1000，與 docker/cascade 相同）執行。Ubuntu 映像內建的 ubuntu 帳號占用 1000，先移除。
# 模型與編譯快取放 /cache（掛 volume）；先建好目錄並給 app，新的 volume 才會沿用這個擁有者。
# 既有 volume 由 root 建立時要先改擁有者，見 docs/ops/ntnu-ops.md §13「語音映像改成非 root」。
ENV XDG_CACHE_HOME=/cache HF_HOME=/cache/huggingface
RUN userdel --remove ubuntu \
    && useradd --uid 1000 --create-home app \
    && install -d -o app -g app /cache /cache/huggingface

WORKDIR /app
# 不沿用來源檔的權限：部署腳本的 umask 讓檔案變成 0600，app 就讀不到
COPY --chmod=0644 docker/cascade/kokoro_server.py /app/
USER app
CMD ["python", "/app/kokoro_server.py"]
