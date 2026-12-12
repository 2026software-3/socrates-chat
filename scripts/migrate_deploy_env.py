#!/usr/bin/env python3
"""互動式遷移精靈：引導將 msi_cubi（staging／prod）既有環境變數遷移至分層設定。

流程（共 4 階段，可隨時 Ctrl-C 中斷或用 --stage prune 續跑第 4 階段）：
  1. 選擇環境（staging／prod／both）與讀取來源（本機檔、SSH 安全抽取、手動填寫 TODO）
  2. 將非機密設定同步寫入進版控的 deploy/{staging,prod}.env（保留註解與順序）
  3. 驗證與部署檢核清單（sbx-test → staging PR／部署 → 正式發布 PR／部署）
  4. 瘦身主機端 .env.staging／.env（備份後原地寫入，只留機密與主機 compose 參數）
"""

from __future__ import annotations

import argparse
import getpass
import json
import os
import re
import shlex
import subprocess
import sys
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path

ACTIVE_RE = re.compile(r"^([A-Z][A-Z0-9_]*)=(.*)$")
COMMENTED_RE = re.compile(r"^#\s*([A-Z][A-Z0-9_]*)=(.*)$")

DEFAULT_HOST_FILES = {
    "staging": Path("/var/lib/socrates-staging/.env.staging"),
    "prod": Path("/var/lib/socrates-prod/.env"),
}

ENV_LABELS = {
    "staging": "staging（socrates-staging）",
    "prod": "正式環境（socrates-ntnu）",
}

RETIRED_HOST_AI_KEYS = frozenset(
    {
        "OPENAI_API_KEY",
        "OPENAI_API_KEYS",
        "OPENAI_API_KEYS_FILE",
        "OPENAI_MODEL",
        "OPENAI_FALLBACK_MODELS",
        "OPENAI_REASONING_EFFORT",
    }
)


class TerminalStyle:
    """終端機 ANSI 樣式；非 TTY 時自動退化為純文字。"""

    def __init__(self, stream: object | None = None) -> None:
        target = stream if stream is not None else sys.stdout
        is_tty = hasattr(target, "isatty") and bool(target.isatty())
        self.bold = "\033[1m" if is_tty else ""
        self.dim = "\033[2m" if is_tty else ""
        self.blue = "\033[34m" if is_tty else ""
        self.green = "\033[32m" if is_tty else ""
        self.yellow = "\033[33m" if is_tty else ""
        self.red = "\033[31m" if is_tty else ""
        self.reset = "\033[0m" if is_tty else ""


@dataclass(frozen=True)
class EnvTemplate:
    active: dict[str, str]
    commented: dict[str, str]
    todos: list[str]

    @property
    def all_keys(self) -> set[str]:
        return set(self.active) | set(self.commented)


@dataclass(frozen=True)
class SyncItem:
    key: str
    new_value: str
    current_value: str | None
    kind: str  # "todo" | "changed" | "unchanged"


@dataclass(frozen=True)
class PrunePlan:
    remove: list[str] = field(default_factory=list)
    remove_retired: list[str] = field(default_factory=list)
    keep_secret: list[str] = field(default_factory=list)
    keep_pending_config: list[str] = field(default_factory=list)
    keep_unknown: list[str] = field(default_factory=list)

    @property
    def all_remove(self) -> list[str]:
        return [*self.remove, *self.remove_retired]


def strip_matching_quotes(raw: str) -> str:
    """移除 .env 值外層成對的單引號或雙引號，用於值比對與正規化。"""
    trimmed = raw.strip()
    if len(trimmed) >= 2 and (
        (trimmed[0] == "'" and trimmed[-1] == "'") or (trimmed[0] == '"' and trimmed[-1] == '"')
    ):
        return trimmed[1:-1]
    return trimmed


def format_env_value(raw_value: str) -> str:
    """將值安全格式化為 Docker Compose v2 與 dotenvy 相容的 .env 右側值。"""
    unquoted = strip_matching_quotes(raw_value)
    if "\n" in unquoted or "\r" in unquoted:
        raise ValueError("環境變數值不可包含換行字元")
    if not unquoted:
        return ""
    needs_quotes = any(ch in unquoted for ch in (" ", "\t", '"', "#", "$"))
    if "'" in unquoted:
        escaped = unquoted.replace("\\", "\\\\").replace('"', '\\"')
        return f'"{escaped}"'
    if needs_quotes:
        return f"'{unquoted}'"
    return unquoted


def parse_env_template(content: str) -> EnvTemplate:
    """解析 deploy/*.env 或 *.secrets.example，區分啟用鍵、註解鍵與 # TODO 區塊。"""
    active: dict[str, str] = {}
    commented: dict[str, str] = {}
    todos: list[str] = []
    todo_active = False

    for line in content.splitlines():
        stripped = line.strip()
        if not stripped:
            todo_active = False
            continue
        if stripped.startswith("# TODO:"):
            todo_active = True
            continue
        if m := ACTIVE_RE.match(stripped):
            key, val = m.group(1), strip_matching_quotes(m.group(2))
            active[key] = val
            todo_active = False
            continue
        if m := COMMENTED_RE.match(stripped):
            key, val = m.group(1), strip_matching_quotes(m.group(2))
            commented.setdefault(key, val)
            if todo_active and key not in todos:
                todos.append(key)
            continue
        if not stripped.startswith("#"):
            todo_active = False

    return EnvTemplate(active=active, commented=commented, todos=todos)


def load_template_file(path: Path) -> EnvTemplate:
    return parse_env_template(path.read_text(encoding="utf-8"))


def parse_host_env(content: str) -> dict[str, str]:
    """解析主機端 .env / .env.staging 的啟用鍵值對（保留最後一次出現的值）。"""
    pairs: dict[str, str] = {}
    for line in content.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if m := ACTIVE_RE.match(stripped):
            pairs[m.group(1)] = strip_matching_quotes(m.group(2))
    return pairs


def extract_non_secret_config(
    host_content: str,
    config_template: EnvTemplate,
    secrets_template: EnvTemplate,
) -> dict[str, str]:
    """只抽取同時存在於 Config 白名單且不在 Secrets 名單中的鍵，機密值立即丟棄。"""
    allowed = config_template.all_keys - secrets_template.all_keys
    raw_pairs = parse_host_env(host_content)
    return {k: v for k, v in raw_pairs.items() if k in allowed}


def classify_sync_items(
    extracted: dict[str, str],
    config_template: EnvTemplate,
) -> list[SyncItem]:
    """比對主機抽取到的非機密值與 deploy/*.env 現況，分類為待補齊／變更／一致。"""
    items: list[SyncItem] = []
    for key in sorted(extracted):
        new_val = extracted[key]
        if key in config_template.active:
            cur = config_template.active[key]
            kind = "unchanged" if cur == new_val else "changed"
            items.append(SyncItem(key=key, new_value=new_val, current_value=cur, kind=kind))
        elif key in config_template.commented:
            items.append(SyncItem(key=key, new_value=new_val, current_value=None, kind="todo"))
    return items


def apply_config_updates(content: str, updates: dict[str, str]) -> str:
    """原地更新 deploy/*.env：取消註解或覆寫指定鍵，完整保留原有註解與順序。"""
    if not updates:
        return content

    remaining = dict(updates)
    out_lines: list[str] = []
    for line in content.splitlines():
        stripped = line.strip()
        if m := ACTIVE_RE.match(stripped):
            key = m.group(1)
            if key in remaining:
                formatted = format_env_value(remaining.pop(key))
                out_lines.append(f"{key}={formatted}")
                continue
        elif m := COMMENTED_RE.match(stripped):
            key = m.group(1)
            if key in remaining:
                formatted = format_env_value(remaining.pop(key))
                out_lines.append(f"{key}={formatted}")
                continue
        out_lines.append(line)

    if remaining:
        out_lines.append("")
        for key in sorted(remaining):
            out_lines.append(f"{key}={format_env_value(remaining[key])}")

    trailing_newline = "\n" if content.endswith("\n") or not content else ""
    return "\n".join(out_lines) + trailing_newline


def plan_host_prune_from_keys(
    host_keys: Iterable[str],
    config_template: EnvTemplate,
    secrets_template: EnvTemplate,
) -> PrunePlan:
    """只依鍵名清單規劃第 4 階段主機檔瘦身（不接觸任何值）：移除 deploy/*.env 已啟用非機密鍵與已淘汰系統 AI 鍵。"""
    active_config_keys = set(config_template.active)
    commented_config_keys = set(config_template.commented) - active_config_keys
    secret_keys = secrets_template.all_keys

    seen: set[str] = set()
    plan = PrunePlan()

    for key in host_keys:
        if key in seen:
            continue
        seen.add(key)

        if key in secret_keys:
            plan.keep_secret.append(key)
        elif key in active_config_keys:
            plan.remove.append(key)
        elif key in RETIRED_HOST_AI_KEYS:
            plan.remove_retired.append(key)
        elif key in commented_config_keys:
            plan.keep_pending_config.append(key)
        else:
            plan.keep_unknown.append(key)

    return plan


def plan_host_prune(
    host_content: str,
    config_template: EnvTemplate,
    secrets_template: EnvTemplate,
) -> PrunePlan:
    """規劃第 4 階段主機檔瘦身：移除 deploy/*.env 已啟用非機密鍵與已淘汰系統 AI 鍵。"""
    keys: list[str] = []
    for line in host_content.splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if m := ACTIVE_RE.match(stripped):
            keys.append(m.group(1))
    return plan_host_prune_from_keys(keys, config_template, secrets_template)


def render_pruned_host_env(host_content: str, remove_keys: Iterable[str]) -> str:
    """依 remove_keys 移除指定啟用行並保留其餘內容與註解，不改動未指定的任何鍵。"""
    remove_set = set(remove_keys)
    out_lines: list[str] = []
    for line in host_content.splitlines():
        stripped = line.strip()
        if not stripped.startswith("#") and (m := ACTIVE_RE.match(stripped)):
            if m.group(1) in remove_set:
                continue
        out_lines.append(line)

    # 收斂連續空行（超過兩行壓成兩行）
    collapsed: list[str] = []
    blank_streak = 0
    for line in out_lines:
        if not line.strip():
            blank_streak += 1
            if blank_streak <= 2:
                collapsed.append(line)
        else:
            blank_streak = 0
            collapsed.append(line)

    while collapsed and not collapsed[0].strip():
        collapsed.pop(0)
    while collapsed and not collapsed[-1].strip():
        collapsed.pop()

    return ("\n".join(collapsed) + "\n") if collapsed else ""


def backup_and_write_inplace(
    target_path: Path,
    new_content: str,
    backup_dir: Path,
    env_name: str,
    timestamp: str | None = None,
) -> Path:
    """在 $HOME/.socrates-env-backups 建立 0600 備份後，以原地覆寫保留既有擁有者與權限。"""
    backup_dir.mkdir(parents=True, exist_ok=True)
    stamp = timestamp or datetime.now().strftime("%Y%m%d-%H%M%S")
    backup_path = backup_dir / f"{env_name}.env.{stamp}.bak"
    original = target_path.read_text(encoding="utf-8")

    fd = os.open(backup_path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(original)
    os.chmod(backup_path, 0o600)

    # 原地寫入：不透過暫存檔 rename，避免在 root 擁有的部署目錄裡失敗或改變擁有者／權限。
    with target_path.open("w", encoding="utf-8") as fh:
        fh.write(new_content)
    return backup_path


REMOTE_EXTRACT_PY = (
    "import json, re, sys; "
    "allowed = set(sys.argv[2:]); "
    "out = {}; "
    "raw = open(sys.argv[1], encoding='utf-8').read(); "
    "[out.__setitem__(m.group(1), m.group(2).strip()) "
    "for line in raw.splitlines() "
    "if (s := line.strip()) and not s.startswith('#') "
    "and (m := re.match(r'^([A-Z][A-Z0-9_]*)=(.*)$', s)) and m.group(1) in allowed]; "
    "print(json.dumps(out, ensure_ascii=False))"
)

REMOTE_LIST_KEYS_PY = (
    "import json, re, sys; "
    "raw = open(sys.argv[1], encoding='utf-8').read(); "
    "keys = [m.group(1) for line in raw.splitlines() "
    "if (s := line.strip()) and not s.startswith('#') "
    "and (m := re.match(r'^([A-Z][A-Z0-9_]*)=', s))]; "
    "print(json.dumps(keys))"
)

LOCAL_SUDO_PRUNE_PY = (
    "import os, pathlib, re, sys, time; "
    "target = pathlib.Path(sys.argv[1]); "
    "bdir = pathlib.Path(sys.argv[2]); "
    "env_name = sys.argv[3]; "
    "uid, gid = int(sys.argv[4]), int(sys.argv[5]); "
    "drop = set(sys.argv[6:]); "
    "bdir.mkdir(parents=True, exist_ok=True); "
    "orig = target.read_text(encoding='utf-8'); "
    "bak = bdir / f'{env_name}.env.{time.strftime(\"%Y%m%d-%H%M%S\")}.bak'; "
    "fd = os.open(bak, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600); "
    "os.fdopen(fd, 'w', encoding='utf-8').write(orig); "
    "os.chown(bak, uid, gid); "
    "kept = [l for l in orig.splitlines() if not (not l.strip().startswith('#') "
    "and (m := re.match(r'^([A-Z][A-Z0-9_]*)=', l.strip())) and m.group(1) in drop)]; "
    "target.open('w', encoding='utf-8').write(('\\n'.join(kept).strip() + '\\n') if kept else ''); "
    "print(str(bak))"
)


def ensure_local_sudo(io: WizardIO, reason: str) -> bool:
    """檢查本機 sudo 權限；未快取時提示使用者並呼叫 `sudo -v` 直接完成互動授權。"""
    probe = subprocess.run(["sudo", "-n", "true"], check=False, capture_output=True, text=True)
    if probe.returncode == 0:
        return True
    if not io.confirm(f"{reason}，要現在授權 sudo 嗎？", default_yes=True):
        return False
    proc = subprocess.run(["sudo", "-v"], check=False)
    if proc.returncode != 0:
        io.warn("sudo 授權失敗或已取消")
        return False
    io.ok("已取得本機 sudo 授權")
    return True


def local_sudo_extract_non_secret_env(
    target_path: Path,
    allowed_keys: set[str],
) -> dict[str, str]:
    """透過本機 sudo -n 只抽取白名單內的非機密鍵，機密值不進入精靈程序。"""
    allowed_sorted = sorted(allowed_keys)
    proc = subprocess.run(
        ["sudo", "-n", "python3", "-c", REMOTE_EXTRACT_PY, str(target_path), *allowed_sorted],
        check=False,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.strip() or f"sudo 讀取失敗（exit={proc.returncode}）")
    parsed = json.loads(proc.stdout)
    return {
        k: strip_matching_quotes(str(v))
        for k, v in parsed.items()
        if k in allowed_keys and isinstance(v, str)
    }


def local_sudo_list_host_keys(target_path: Path) -> list[str]:
    """透過本機 sudo -n 只列出主機端檔案的啟用鍵名（不讀取任何值）。"""
    proc = subprocess.run(
        ["sudo", "-n", "python3", "-c", REMOTE_LIST_KEYS_PY, str(target_path)],
        check=False,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.strip() or f"sudo 列鍵失敗（exit={proc.returncode}）")
    return [str(k) for k in json.loads(proc.stdout)]


def local_sudo_backup_and_prune(
    target_path: Path,
    remove_keys: list[str],
    backup_dir: Path,
    env_name: str,
) -> Path:
    """透過本機 sudo -n 建立呼叫端擁有的 0600 備份後原地瘦身目標檔案。"""
    proc = subprocess.run(
        [
            "sudo",
            "-n",
            "python3",
            "-c",
            LOCAL_SUDO_PRUNE_PY,
            str(target_path),
            str(backup_dir),
            env_name,
            str(os.getuid()),
            str(os.getgid()),
            *remove_keys,
        ],
        check=False,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.strip() or f"sudo 寫入失敗（exit={proc.returncode}）")
    return Path(proc.stdout.strip())


def _is_sudo_password_error(stderr: str) -> bool:
    low = stderr.lower()
    return any(
        token in low
        for token in (
            "sorry, try again",
            "incorrect password",
            "authentication failure",
            "a password is required",
            "密碼",
        )
    )


def _run_ssh_sudo_python(
    io: WizardIO,
    ssh_host: str,
    remote_py: str,
    remote_args: list[str],
    use_sudo: bool,
    max_attempts: int = 3,
) -> str:
    """經 SSH 執行 Python 片段；若遠端需要 sudo 密碼則在精靈內安全詢問並透過 stdin 傳給 sudo -S。"""
    if not use_sudo:
        remote_cmd = shlex.join(["python3", "-c", remote_py, *remote_args])
        proc = subprocess.run(
            ["ssh", ssh_host, remote_cmd],
            check=False,
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            raise RuntimeError(proc.stderr.strip() or f"ssh 指令失敗（exit={proc.returncode}）")
        return proc.stdout

    probe_cmd = shlex.join(["sudo", "-n", "python3", "-c", remote_py, *remote_args])
    probe = subprocess.run(
        ["ssh", "-o", "BatchMode=yes", ssh_host, probe_cmd],
        check=False,
        capture_output=True,
        text=True,
    )
    if probe.returncode == 0:
        return probe.stdout

    if not io.confirm(f"在 {ssh_host} 執行 sudo 需要密碼授權，現在輸入密碼嗎？", default_yes=True):
        raise PermissionError("使用者取消遠端 sudo 授權")

    sudo_cmd = shlex.join(["sudo", "-S", "-p", "", "python3", "-c", remote_py, *remote_args])
    last_err = probe.stderr.strip()
    for attempt in range(1, max_attempts + 1):
        pw = io.ask_password(f"[sudo] {ssh_host} 密碼（第 {attempt}/{max_attempts} 次，不回顯）：")
        if not pw:
            raise PermissionError("未輸入 sudo 密碼，已取消授權")
        try:
            proc = subprocess.run(
                ["ssh", ssh_host, sudo_cmd],
                input=f"{pw}\n",
                check=False,
                capture_output=True,
                text=True,
            )
        finally:
            pw = ""
        if proc.returncode == 0:
            io.ok(f"已通過 {ssh_host} 的 sudo 授權")
            return proc.stdout
        last_err = proc.stderr.strip()
        if not _is_sudo_password_error(last_err):
            break
        io.warn("sudo 密碼不正確，請重試")

    raise RuntimeError(last_err or "遠端 sudo 授權失敗")


def ssh_extract_non_secret_env(
    ssh_host: str,
    remote_path: Path,
    allowed_keys: set[str],
    use_sudo: bool,
    io: WizardIO | None = None,
) -> dict[str, str]:
    """透過 SSH 在遠端只抽取白名單內的非機密鍵，機密值不離開遠端主機。"""
    wiz = io or WizardIO()
    allowed_sorted = sorted(allowed_keys)
    stdout = _run_ssh_sudo_python(
        wiz,
        ssh_host,
        REMOTE_EXTRACT_PY,
        [str(remote_path), *allowed_sorted],
        use_sudo=use_sudo,
    )
    parsed = json.loads(stdout)
    return {
        k: strip_matching_quotes(str(v))
        for k, v in parsed.items()
        if k in allowed_keys and isinstance(v, str)
    }


def ssh_list_host_keys(
    io: WizardIO,
    ssh_host: str,
    remote_path: Path,
    use_sudo: bool,
) -> list[str]:
    """透過 SSH 只取回遠端主機檔的啟用鍵名（不含任何值）。"""
    stdout = _run_ssh_sudo_python(
        io,
        ssh_host,
        REMOTE_LIST_KEYS_PY,
        [str(remote_path)],
        use_sudo=use_sudo,
    )
    return [str(k) for k in json.loads(stdout)]


def _build_remote_prune_script_and_cmd(
    remote_path: Path,
    remove_keys: list[str],
    env_name: str,
    use_sudo: bool,
) -> str:
    remote_py = (
        "import os, pathlib, re, sys, time; "
        "target = pathlib.Path(sys.argv[1]); "
        "env_name = sys.argv[2]; "
        "drop = set(sys.argv[3:]); "
        "bdir = pathlib.Path.home() / '.socrates-env-backups'; "
        "bdir.mkdir(parents=True, exist_ok=True); "
        "orig = target.read_text(encoding='utf-8'); "
        "bak = bdir / f'{env_name}.env.{time.strftime(\"%Y%m%d-%H%M%S\")}.bak'; "
        "fd = os.open(bak, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600); "
        "os.fdopen(fd, 'w', encoding='utf-8').write(orig); "
        "kept = [l for l in orig.splitlines() if not (not l.strip().startswith('#') "
        "and (m := re.match(r'^([A-Z][A-Z0-9_]*)=', l.strip())) and m.group(1) in drop)]; "
        "target.open('w', encoding='utf-8').write(('\\n'.join(kept).strip() + '\\n') if kept else ''); "
        "print(f'已備份至 {bak} 並原地更新 {target}（移除 {len(drop)} 項）')"
    )
    prefix = ["sudo", "python3"] if use_sudo else ["python3"]
    return shlex.join([*prefix, "-c", remote_py, str(remote_path), env_name, *remove_keys])


def build_remote_prune_command(
    ssh_host: str,
    remote_path: Path,
    remove_keys: list[str],
    env_name: str,
    use_sudo: bool,
) -> str:
    """產生可在遠端執行的安全瘦身指令（僅傳入要刪除的鍵名清單，不含任何值）。"""
    remote_cmd = _build_remote_prune_script_and_cmd(remote_path, remove_keys, env_name, use_sudo)
    return f"ssh -t {shlex.quote(ssh_host)} {shlex.quote(remote_cmd)}"


def execute_remote_prune(
    ssh_host: str,
    remote_path: Path,
    remove_keys: list[str],
    env_name: str,
    use_sudo: bool,
) -> int:
    """以 ssh -t 直接接管終端互動，於遠端執行備份與原地瘦身（支援遠端 sudo 互動提示）。"""
    remote_cmd = _build_remote_prune_script_and_cmd(remote_path, remove_keys, env_name, use_sudo)
    proc = subprocess.run(["ssh", "-t", ssh_host, remote_cmd], check=False)
    return proc.returncode


class WizardIO:
    """可替換 I/O 的互動精靈介面，方便測試與終端使用。"""

    def __init__(
        self,
        input_fn: Callable[[str], str] = input,
        output_fn: Callable[[str], None] = print,
        style: TerminalStyle | None = None,
        password_fn: Callable[[str], str] = getpass.getpass,
    ) -> None:
        self.input_fn = input_fn
        self.output_fn = output_fn
        self.style = style or TerminalStyle()
        self.password_fn = password_fn

    def say(self, msg: str = "") -> None:
        self.output_fn(msg)

    def stage(self, idx: int, total: int, title: str) -> None:
        s = self.style
        self.output_fn("")
        self.output_fn(f"{s.bold}{s.blue}▸ Stage {idx}/{total} · {title}{s.reset}")

    def warn(self, msg: str) -> None:
        s = self.style
        self.output_fn(f"{s.yellow}⚠ {msg}{s.reset}")

    def ok(self, msg: str) -> None:
        s = self.style
        self.output_fn(f"{s.green}✓ {msg}{s.reset}")

    def ask(self, prompt: str, default: str = "") -> str:
        suffix = f" [{default}]" if default else ""
        try:
            ans = self.input_fn(f"  {prompt}{suffix}: ").strip()
        except EOFError:
            return default
        return ans if ans else default

    def ask_password(self, prompt: str) -> str:
        try:
            return self.password_fn(f"  {prompt}")
        except EOFError:
            return ""

    def confirm(self, prompt: str, default_yes: bool = True) -> bool:
        hint = "[Y/n]" if default_yes else "[y/N]"
        while True:
            ans = self.ask(f"{prompt} {hint}").lower()
            if not ans:
                return default_yes
            if ans in {"y", "yes"}:
                return True
            if ans in {"n", "no"}:
                return False
            self.warn("請輸入 y 或 n")


def resolve_repo_root(start: Path | None = None) -> Path:
    base = (start or Path(__file__).resolve().parent.parent).resolve()
    if (base / "deploy" / "prod.env").is_file() and (base / "deploy" / "staging.env").is_file():
        return base
    raise FileNotFoundError(f"在 {base} 找不到 deploy/{{prod,staging}}.env，請在工作樹根目錄執行")


def choose_envs(io: WizardIO, preset: str | None) -> list[str]:
    if preset == "both":
        return ["staging", "prod"]
    if preset in {"staging", "prod"}:
        return [preset]

    io.say("  請選擇要遷移的環境（建議先從 staging 開始）：")
    io.say("    1) staging")
    io.say("    2) prod")
    io.say("    3) both（先 staging，再 prod）")
    while True:
        choice = io.ask("選擇", "3")
        if choice in {"1", "staging"}:
            return ["staging"]
        if choice in {"2", "prod"}:
            return ["prod"]
        if choice in {"3", "both"}:
            return ["staging", "prod"]
        io.warn("請輸入 1、2 或 3")


def choose_source_mode(io: WizardIO, ssh_host: str | None) -> str:
    if ssh_host:
        return "ssh"
    io.say("  請選擇如何取得現行非機密設定：")
    io.say("    1) 讀取本機檔案（直接在這台 msi_cubi 上執行時使用）")
    io.say("    2) 透過 SSH 從 msi_cubi 安全抽取（只傳回非機密白名單鍵）")
    io.say("    3) 手動輸入（只詢問 deploy/*.env 中標記 # TODO 的項目）")
    while True:
        choice = io.ask("選擇", "1")
        if choice in {"1", "local"}:
            return "local"
        if choice in {"2", "ssh"}:
            return "ssh"
        if choice in {"3", "manual"}:
            return "manual"
        io.warn("請輸入 1、2 或 3")


def prompt_manual_todos(
    io: WizardIO,
    env_name: str,
    config_template: EnvTemplate,
) -> dict[str, str]:
    io.say(f"\n  [{ENV_LABELS[env_name]}] 請輸入待補齊的 # TODO 項目（直接按 Enter 略過）：")
    collected: dict[str, str] = {}
    for key in config_template.todos:
        val = io.ask(f"{key}")
        if val:
            collected[key] = strip_matching_quotes(val)
    return collected


def collect_for_env(
    io: WizardIO,
    env_name: str,
    source_mode: str,
    host_file: Path,
    ssh_host: str | None,
    config_template: EnvTemplate,
    secrets_template: EnvTemplate,
) -> dict[str, str]:
    allowed = config_template.all_keys - secrets_template.all_keys
    if source_mode == "manual":
        return prompt_manual_todos(io, env_name, config_template)

    if source_mode == "local":
        try:
            is_file = host_file.is_file()
            parent_accessible = os.access(host_file.parent, os.R_OK | os.X_OK)
        except PermissionError:
            is_file = False
            parent_accessible = False

        if not is_file and not parent_accessible:
            if ensure_local_sudo(io, f"讀取 {host_file} 需要本機 sudo 權限"):
                try:
                    return local_sudo_extract_non_secret_env(host_file, allowed)
                except Exception as exc:
                    io.warn(f"sudo 抽取失敗：{exc}")
            if io.confirm("改為手動輸入 TODO 項目？", default_yes=True):
                return prompt_manual_todos(io, env_name, config_template)
            return {}

        if not is_file:
            io.warn(f"找不到本機檔案：{host_file}")
            alt = io.ask("請輸入檔案路徑，或直接按 Enter 改為手動輸入")
            if not alt:
                return prompt_manual_todos(io, env_name, config_template)
            host_file = Path(alt)
        try:
            content = host_file.read_text(encoding="utf-8")
        except PermissionError:
            if ensure_local_sudo(io, f"讀取 {host_file} 需要本機 sudo 權限"):
                try:
                    return local_sudo_extract_non_secret_env(host_file, allowed)
                except Exception as exc:
                    io.warn(f"sudo 抽取失敗：{exc}")
            if io.confirm("改為手動輸入 TODO 項目？", default_yes=True):
                return prompt_manual_todos(io, env_name, config_template)
            return {}
        return extract_non_secret_config(content, config_template, secrets_template)

    # ssh 模式
    host = ssh_host or io.ask("SSH 主機名稱（例如 msi_cubi）", "msi_cubi")
    use_sudo = io.confirm(
        f"讀取 {host}:{host_file} 需要 sudo 嗎？（staging 660 通常不用，prod 600 通常需要）",
        default_yes=(env_name == "prod"),
    )
    try:
        return ssh_extract_non_secret_env(host, host_file, allowed, use_sudo, io=io)
    except Exception as exc:
        io.warn(f"SSH 抽取失敗：{exc}")
        if io.confirm("改為手動輸入 TODO 項目？", default_yes=True):
            return prompt_manual_todos(io, env_name, config_template)
        return {}


def run_sync_stage(
    io: WizardIO,
    repo_root: Path,
    envs: list[str],
    source_mode: str,
    host_files: dict[str, Path],
    ssh_host: str | None,
    dry_run: bool,
) -> None:
    io.stage(2, 4, "同步非機密設定到 deploy/{staging,prod}.env")
    for env_name in envs:
        env_path = repo_root / "deploy" / f"{env_name}.env"
        secrets_path = repo_root / "deploy" / f"{env_name}.secrets.example"
        config_tpl = load_template_file(env_path)
        secrets_tpl = load_template_file(secrets_path)

        extracted = collect_for_env(
            io,
            env_name,
            source_mode,
            host_files[env_name],
            ssh_host,
            config_tpl,
            secrets_tpl,
        )
        items = classify_sync_items(extracted, config_tpl)
        todos = [item for item in items if item.kind == "todo"]
        changed = [item for item in items if item.kind == "changed"]
        unchanged = [item for item in items if item.kind == "unchanged"]

        io.say(f"\n  === {ENV_LABELS[env_name]}（{env_path.relative_to(repo_root)}）===")
        io.say(
            f"  待補齊（# TODO／註解）：{len(todos)} 項｜"
            f"與版控不同：{len(changed)} 項｜已一致：{len(unchanged)} 項"
        )

        updates: dict[str, str] = {}
        for item in todos:
            io.say(f"    [待補齊] {item.key} = {format_env_value(item.new_value)}")
            if io.confirm(f"寫入 {item.key}？", default_yes=True):
                updates[item.key] = item.new_value

        for item in changed:
            io.say(f"    [不同] {item.key}: 版控={item.current_value!r} vs 主機={item.new_value!r}")
            if io.confirm(f"以主機值覆寫版控的 {item.key}？", default_yes=False):
                updates[item.key] = item.new_value

        if not updates:
            io.ok(f"{env_path.name} 無需變更")
            continue

        if dry_run:
            io.warn(f"[dry-run] 預計更新 {env_path.name} 共 {len(updates)} 項：{sorted(updates)}")
            continue

        updated_text = apply_config_updates(env_path.read_text(encoding="utf-8"), updates)
        env_path.write_text(updated_text, encoding="utf-8")
        io.ok(f"已更新 {env_path.relative_to(repo_root)}（{len(updates)} 項）")


def run_deploy_checklist_stage(io: WizardIO, repo_root: Path, envs: list[str]) -> bool:
    io.stage(3, 4, "驗證與部署檢核清單")
    io.say("  請先完成以下步驟，確認新版 deploy/*.env 已透過自動部署生效，再瘦身主機秘密檔：")
    io.say("    1) 驗證契約與設定載入：sbx-test backend")
    io.say("    2) 檢視差異並提交：git diff -- deploy/ && git add deploy/ ... && git commit")
    if "staging" in envs:
        io.say(
            "    3) 開 PR 合併到 deploy/msi-cubi-staging → 核准 Staging deploy → 確認 /ready 回 200"
        )
    if "prod" in envs:
        io.say(
            "    4) 合併自動發布 PR 到 deploy/msi-cubi-intel → 核准 Production deploy → 確認 /ready 回 200"
        )

    diff_proc = subprocess.run(
        ["git", "-C", str(repo_root), "diff", "--stat", "--", "deploy/"],
        check=False,
        capture_output=True,
        text=True,
    )
    if diff_proc.returncode == 0 and diff_proc.stdout.strip():
        io.say("\n  目前 deploy/ 變更摘要：")
        for line in diff_proc.stdout.strip().splitlines():
            io.say(f"    {line}")

    ready = io.confirm("\n是否已完成上述部署且服務健康檢查正常，要繼續進行主機秘密檔瘦身？", False)
    if not ready:
        io.say("\n  已暫停於第 3 階段。部署完成後可用以下指令直接從第 4 階段繼續：")
        io.say("    python3 scripts/migrate_deploy_env.py --stage prune")
        return False
    return True


def _print_prune_plan(io: WizardIO, env_file_name: str, plan: PrunePlan) -> None:
    io.say(f"  將移除（已由 {env_file_name} 接管）：{plan.remove or ['（無）']}")
    if plan.remove_retired:
        io.say(
            f"  將移除（已淘汰的系統 AI 環境變數，改由後台「系統 AI」管理）：{plan.remove_retired}"
        )
    io.say(f"  將保留（機密／主機參數）：{len(plan.keep_secret)} 項 {plan.keep_secret}")
    if plan.keep_pending_config:
        io.warn(f"  將保留（尚未在 {env_file_name} 取消註解）：{plan.keep_pending_config}")
    if plan.keep_unknown:
        io.warn(f"  將保留（未登錄於範本）：{plan.keep_unknown}")


def _print_recreate_hint(io: WizardIO, env_name: str) -> None:
    io.say("  請執行 compose 重建並驗證 /ready：")
    if env_name == "staging":
        io.say(
            "    cd /var/lib/socrates-staging && "
            "STAGING_APP_IMAGE_TAG=$(docker inspect -f '{{.Config.Image}}' "
            "socrates-staging-staging-app-1 | cut -d: -f2) "
            "docker compose -f docker-compose.staging.yml up -d --no-build --no-deps "
            "--force-recreate staging-app"
        )
    else:
        io.say(
            "    cd /var/lib/socrates-prod && "
            "APP_IMAGE_TAG=$(docker inspect -f '{{.Config.Image}}' "
            "socrates-ntnu-app-1 | cut -d: -f2) "
            "docker compose -f docker-compose.yml -f docker-compose.intel.yml "
            "-f docker-compose.msi-prod.yml -f docker-compose.tunnel.yml "
            "--profile app --profile cascade --profile proxy --profile tunnel "
            "up -d --no-build --no-deps --force-recreate app"
        )


def _run_remote_prune_for_env(
    io: WizardIO,
    env_name: str,
    target: Path,
    env_path: Path,
    config_tpl: EnvTemplate,
    secrets_tpl: EnvTemplate,
    host: str,
    dry_run: bool,
) -> None:
    use_sudo = io.confirm(
        f"在 {host} 處理 {target} 需要 sudo 嗎？",
        default_yes=(env_name == "prod"),
    )
    remove_keys: list[str]
    if io.confirm(f"先透過 SSH 檢視 {host}:{target} 的鍵名（不讀取任何值）以精確比對嗎？", True):
        try:
            remote_keys = ssh_list_host_keys(io, host, target, use_sudo)
            plan = plan_host_prune_from_keys(remote_keys, config_tpl, secrets_tpl)
            _print_prune_plan(io, env_path.name, plan)
            if not plan.all_remove:
                io.ok(f"{host}:{target} 已是最精簡狀態，無需修改")
                return
            remove_keys = plan.all_remove
        except Exception as exc:
            io.warn(
                f"無法取得遠端鍵名清單（{exc}），改用 {env_path.name} 已啟用清單與已淘汰系統 AI 清單"
            )
            remove_keys = sorted(
                (set(config_tpl.active) | RETIRED_HOST_AI_KEYS) - secrets_tpl.all_keys
            )
    else:
        remove_keys = sorted((set(config_tpl.active) | RETIRED_HOST_AI_KEYS) - secrets_tpl.all_keys)

    if not remove_keys:
        io.ok(f"{env_path.name} 沒有可移除的非機密或已淘汰鍵")
        return

    if dry_run:
        io.warn(f"[dry-run] 預計在 {host}:{target} 移除 {len(remove_keys)} 項：{remove_keys}")
        return

    if io.confirm(
        f"立即透過 ssh -t 在 {host} 備份並原地瘦身 {target}？（會由遠端提示 sudo）",
        default_yes=False,
    ):
        rc = execute_remote_prune(host, target, remove_keys, env_name, use_sudo)
        if rc == 0:
            io.ok(f"已完成遠端 {host}:{target} 瘦身")
            _print_recreate_hint(io, env_name)
        else:
            io.warn(f"遠端瘦身指令結束碼為 {rc}，請檢查上方輸出")
        return

    cmd = build_remote_prune_command(host, target, remove_keys, env_name, use_sudo)
    io.say("  之後可手動執行以下安全指令（僅移除已啟用非機密鍵與已淘汰系統 AI 鍵名，會先備份）：")
    io.say(f"    {cmd}")


def run_prune_stage(
    io: WizardIO,
    repo_root: Path,
    envs: list[str],
    host_files: dict[str, Path],
    ssh_host: str | None,
    dry_run: bool,
) -> None:
    io.stage(4, 4, "瘦身主機端 .env / .env.staging（只留機密）")
    io.warn(
        "注意：本階段會移除已在 deploy/*.env「取消註解啟用」的非機密鍵，"
        "以及已淘汰的系統 AI 環境變數（OPENAI_MODEL／OPENAI_FALLBACK_MODELS／OPENAI_REASONING_EFFORT／OPENAI_API_KEY*）；"
    )
    io.warn("      仍在註解（# TODO）中的鍵、所有機密與主機參數都會完整保留。")

    backup_dir = Path.home() / ".socrates-env-backups"

    for env_name in envs:
        env_path = repo_root / "deploy" / f"{env_name}.env"
        secrets_path = repo_root / "deploy" / f"{env_name}.secrets.example"
        config_tpl = load_template_file(env_path)
        secrets_tpl = load_template_file(secrets_path)
        target = host_files[env_name]

        io.say(f"\n  === {ENV_LABELS[env_name]}（{target}）===")
        if ssh_host:
            _run_remote_prune_for_env(
                io, env_name, target, env_path, config_tpl, secrets_tpl, ssh_host, dry_run
            )
            continue

        try:
            is_file = target.is_file()
            parent_accessible = os.access(target.parent, os.R_OK | os.X_OK)
        except PermissionError:
            is_file = False
            parent_accessible = False

        if not is_file and parent_accessible:
            if io.confirm(f"本機找不到 {target}，要改為透過 SSH 瘦身遠端檔案嗎？", True):
                host = io.ask("SSH 主機名稱", "msi_cubi")
                _run_remote_prune_for_env(
                    io, env_name, target, env_path, config_tpl, secrets_tpl, host, dry_run
                )
            continue

        host_content: str | None = None
        use_local_sudo = False
        if is_file:
            try:
                host_content = target.read_text(encoding="utf-8")
                if not os.access(target, os.W_OK):
                    use_local_sudo = True
            except PermissionError:
                use_local_sudo = True
        else:
            use_local_sudo = True

        if host_content is not None:
            plan = plan_host_prune(host_content, config_tpl, secrets_tpl)
        else:
            if not ensure_local_sudo(io, f"讀取 {target} 需要本機 sudo 權限"):
                continue
            try:
                keys = local_sudo_list_host_keys(target)
            except Exception as exc:
                io.warn(f"sudo 列鍵失敗：{exc}")
                continue
            plan = plan_host_prune_from_keys(keys, config_tpl, secrets_tpl)

        _print_prune_plan(io, env_path.name, plan)

        if not plan.all_remove:
            io.ok(f"{target} 已是最精簡狀態，無需修改")
            continue

        if dry_run:
            io.warn(f"[dry-run] 預計移除 {len(plan.all_remove)} 項，不會修改 {target}")
            continue

        if not io.confirm(f"確認備份至 {backup_dir} 並原地寫入瘦身後的 {target}？", False):
            io.say("  已略過")
            continue

        if use_local_sudo or host_content is None:
            if not ensure_local_sudo(io, f"寫入 {target} 需要本機 sudo 權限"):
                continue
            backup_path = local_sudo_backup_and_prune(target, plan.all_remove, backup_dir, env_name)
        else:
            pruned = render_pruned_host_env(host_content, plan.all_remove)
            backup_path = backup_and_write_inplace(target, pruned, backup_dir, env_name)

        io.ok(f"已備份至 {backup_path}（0600）並原地更新 {target}")
        _print_recreate_hint(io, env_name)


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="引導將 msi_cubi（staging／prod）環境變數遷移至 deploy/*.env 與主機純秘密檔"
    )
    parser.add_argument(
        "--env",
        choices=["staging", "prod", "both"],
        help="指定要處理的環境",
    )
    parser.add_argument(
        "--stage",
        choices=["all", "collect", "prune"],
        default="all",
        help="執行階段：all（完整 4 階段）、collect（僅階段 1–3）、prune（僅階段 4 主機瘦身）",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="僅預覽差異與計畫，不寫入任何檔案",
    )
    parser.add_argument(
        "--staging-host-file",
        type=Path,
        default=DEFAULT_HOST_FILES["staging"],
        help="staging 主機端 .env.staging 路徑",
    )
    parser.add_argument(
        "--prod-host-file",
        type=Path,
        default=DEFAULT_HOST_FILES["prod"],
        help="正式環境主機端 .env 路徑",
    )
    parser.add_argument(
        "--ssh",
        dest="ssh_host",
        help="透過 SSH 從遠端主機（例如 msi_cubi）安全抽取非機密設定",
    )
    return parser


def run_wizard(
    argv: list[str] | None = None,
    io: WizardIO | None = None,
    repo_root: Path | None = None,
) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    wiz = io or WizardIO()
    root = resolve_repo_root(repo_root)
    host_files = {
        "staging": args.staging_host_file,
        "prod": args.prod_host_file,
    }

    s = wiz.style
    wiz.say(f"{s.bold}{s.blue}socrates-chat 部署環境變數遷移精靈{s.reset}")
    wiz.say(f"{s.dim}工作目錄：{root}{s.reset}")
    if args.dry_run:
        wiz.warn("目前為 dry-run 模式，不會修改任何檔案。")

    wiz.stage(1, 4, "選擇環境與設定來源")
    envs = choose_envs(wiz, args.env)

    if args.stage in {"all", "collect"}:
        source_mode = choose_source_mode(wiz, args.ssh_host)
        run_sync_stage(wiz, root, envs, source_mode, host_files, args.ssh_host, args.dry_run)
        if args.stage == "collect":
            run_deploy_checklist_stage(wiz, root, envs)
            return 0
        if not run_deploy_checklist_stage(wiz, root, envs):
            return 0

    if args.stage in {"all", "prune"}:
        run_prune_stage(wiz, root, envs, host_files, args.ssh_host, args.dry_run)

    wiz.ok("遷移精靈執行完成。")
    return 0


def main() -> int:
    try:
        return run_wizard()
    except KeyboardInterrupt:
        print("\n已中斷，未完成的部分可隨時重跑或使用 --stage prune 接續。")
        return 130


if __name__ == "__main__":
    raise SystemExit(main())
