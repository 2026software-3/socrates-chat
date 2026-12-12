#!/usr/bin/env python3
"""scripts/migrate_deploy_env.py 的單元測試。"""

from __future__ import annotations

import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import migrate_deploy_env as wiz

REPO_ROOT = Path(__file__).resolve().parent.parent


class TestMigrateDeployEnv(unittest.TestCase):
    def test_parses_real_deploy_templates_and_secrets(self) -> None:
        prod_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.env")
        staging_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "staging.env")
        prod_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.secrets.example")
        staging_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "staging.secrets.example")

        for key in ("APP_BASE_URL", "AI_TOTAL_TIMEOUT_SECS", "MONITORED_SERVICES", "SMTP_HOST"):
            self.assertIn(key, prod_tpl.active)
        for key in (
            "APP_BASE_URL",
            "AI_TOTAL_TIMEOUT_SECS",
            "EXPLORATION_MODE",
            "EXPLORATION_PARAMETERS_JSON",
        ):
            self.assertIn(key, staging_tpl.active)
        for retired in ("OPENAI_MODEL", "OPENAI_FALLBACK_MODELS", "OPENAI_REASONING_EFFORT"):
            self.assertNotIn(retired, prod_tpl.all_keys)
            self.assertNotIn(retired, staging_tpl.all_keys)

        synthetic_tpl = wiz.parse_env_template(
            "# TODO: 待遷移\n# OPENAI_MODEL=\n# SMTP_HOST=\n\n# LISTEN_ADDR=\n"
        )
        self.assertEqual(synthetic_tpl.todos, ["OPENAI_MODEL", "SMTP_HOST"])

        self.assertIn("GOOGLE_CLIENT_SECRET", prod_sec.all_keys)
        self.assertIn("CLOUDFLARE_TUNNEL_TOKEN", prod_sec.all_keys)
        self.assertIn("TEACHER_KEY_ENCRYPTION_KEYS", staging_sec.all_keys)
        self.assertNotIn("SMTP_PASSWORD", staging_sec.all_keys)

    def test_extract_non_secret_config_drops_all_secrets_and_pii(self) -> None:
        prod_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.env")
        prod_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.secrets.example")
        host_content = "\n".join(
            [
                "GOOGLE_CLIENT_ID=secret-client-id",
                "GOOGLE_CLIENT_SECRET=super-secret-value",
                "TEACHER_KEY_ENCRYPTION_KEYS=k1:secret-aes-key",
                "SMTP_PASSWORD=secret-smtp-pass",
                "SMTP_USERNAME=smtp-user@example.edu",
                "ADMIN_EMAILS=admin@example.edu",
                "COMPLAINT_TO=complaints@example.edu",
                "CLOUDFLARE_TUNNEL_TOKEN=cf-secret-token",
                "APP_IMAGE_TAG=prod-1234567890ab",
                "OPENAI_MODEL=gpt-4.1-mini",
                "AI_TOTAL_TIMEOUT_SECS=120",
                "SMTP_HOST=smtp.example.edu",
            ]
        )

        extracted = wiz.extract_non_secret_config(host_content, prod_tpl, prod_sec)
        self.assertEqual(
            extracted,
            {
                "AI_TOTAL_TIMEOUT_SECS": "120",
                "SMTP_HOST": "smtp.example.edu",
            },
        )
        for forbidden in (
            "GOOGLE_CLIENT_ID",
            "GOOGLE_CLIENT_SECRET",
            "TEACHER_KEY_ENCRYPTION_KEYS",
            "SMTP_PASSWORD",
            "SMTP_USERNAME",
            "ADMIN_EMAILS",
            "COMPLAINT_TO",
            "CLOUDFLARE_TUNNEL_TOKEN",
            "APP_IMAGE_TAG",
            "OPENAI_MODEL",
        ):
            self.assertNotIn(forbidden, extracted)

    def test_format_env_value_quotes_json_with_spaces_and_double_quotes(self) -> None:
        self.assertEqual(wiz.format_env_value("gpt-4.1-mini"), "gpt-4.1-mini")
        json_val = '{"version":"v2","note":"hello world","drill_limit":5}'
        formatted = wiz.format_env_value(json_val)
        self.assertEqual(formatted, f"'{json_val}'")
        self.assertEqual(wiz.strip_matching_quotes(formatted), json_val)

        monitored = (
            '[{"name":"tts","label":{"en":"Speech synthesis"},'
            '"url":"http://cascade-tts:8100/health"}]'
        )
        self.assertEqual(wiz.format_env_value(monitored), f"'{monitored}'")

    def test_apply_config_updates_uncomments_todos_and_preserves_comments(self) -> None:
        original = (
            "# 區塊說明\n"
            "APP_BASE_URL=https://se3socrateschat.ntnu.cc\n"
            "# TODO: 確認後填入\n"
            "# OPENAI_MODEL=\n"
            "# SMTP_HOST=\n"
            "# SMTP_PORT=587\n"
        )
        updated = wiz.apply_config_updates(
            original,
            {
                "APP_BASE_URL": "https://new.example.edu",
                "OPENAI_MODEL": "gpt-4.1-mini",
                "SMTP_HOST": "smtp.example.edu",
            },
        )
        self.assertEqual(
            updated,
            (
                "# 區塊說明\n"
                "APP_BASE_URL=https://new.example.edu\n"
                "# TODO: 確認後填入\n"
                "OPENAI_MODEL=gpt-4.1-mini\n"
                "SMTP_HOST=smtp.example.edu\n"
                "# SMTP_PORT=587\n"
            ),
        )

    def test_prune_preserves_secrets_unmigrated_todos_inode_and_permissions(self) -> None:
        prod_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.env")
        prod_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.secrets.example")

        # 刻意保留一個仍在 prod.env 註解中的鍵 (SUMMARY_TRANSLATION_RETRY_SECS)，確認不會被誤刪
        host_lines = [
            "# host secrets",
            "GOOGLE_CLIENT_ID=synth-id",
            "GOOGLE_CLIENT_SECRET=SECRET_CLIENT_VAL",
            "TEACHER_KEY_ENCRYPTION_KEYS=k1:SECRET_TEACHER_VAL",
            "CLOUDFLARE_TUNNEL_TOKEN=SECRET_CF_VAL",
            "APP_IMAGE_TAG=prod-abcdef123456",
            "COOKIE_SECURE=true",
            "LOG_FORMAT=json",
            "SUMMARY_TRANSLATION_RETRY_SECS=60",
            "CUSTOM_UNKNOWN_VAR=keep-me",
        ]
        host_raw = "\n".join(host_lines) + "\n"

        plan = wiz.plan_host_prune(host_raw, prod_tpl, prod_sec)
        self.assertEqual(plan.remove, ["COOKIE_SECURE", "LOG_FORMAT"])
        self.assertIn("SUMMARY_TRANSLATION_RETRY_SECS", plan.keep_pending_config)
        self.assertIn("CUSTOM_UNKNOWN_VAR", plan.keep_unknown)
        for sec in (
            "GOOGLE_CLIENT_ID",
            "GOOGLE_CLIENT_SECRET",
            "TEACHER_KEY_ENCRYPTION_KEYS",
            "CLOUDFLARE_TUNNEL_TOKEN",
            "APP_IMAGE_TAG",
        ):
            self.assertIn(sec, plan.keep_secret)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            host_file = tmp_path / ".env"
            host_file.write_text(host_raw, encoding="utf-8")
            os.chmod(host_file, 0o660)
            orig_stat = host_file.stat()

            backup_dir = tmp_path / "backups"
            pruned_text = wiz.render_pruned_host_env(host_raw, plan.remove)
            bak = wiz.backup_and_write_inplace(
                host_file,
                pruned_text,
                backup_dir,
                "prod",
                timestamp="20261212-010000",
            )

            self.assertTrue(bak.is_file())
            self.assertEqual(stat.S_IMODE(bak.stat().st_mode), 0o600)
            self.assertEqual(bak.read_text(encoding="utf-8"), host_raw)

            new_stat = host_file.stat()
            self.assertEqual(new_stat.st_ino, orig_stat.st_ino)
            self.assertEqual(stat.S_IMODE(new_stat.st_mode), 0o660)

            final_text = host_file.read_text(encoding="utf-8")
            self.assertNotIn("COOKIE_SECURE=", final_text)
            self.assertNotIn("LOG_FORMAT=", final_text)
            self.assertIn("GOOGLE_CLIENT_SECRET=SECRET_CLIENT_VAL", final_text)
            self.assertIn("SUMMARY_TRANSLATION_RETRY_SECS=60", final_text)
            self.assertIn("CUSTOM_UNKNOWN_VAR=keep-me", final_text)

    def test_interactive_wizard_manual_and_prune_dry_run_never_leak_secrets(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp) / "repo"
            shutil.copytree(REPO_ROOT / "deploy", tmp_root / "deploy")
            # 使用合成的 staging.env 含 # TODO 欄位，確保手動補齊流程測試不受真實環境值異動影響
            (tmp_root / "deploy" / "staging.env").write_text(
                "\n".join(
                    [
                        "APP_BASE_URL=https://staging.se3socrateschat.ntnu.cc",
                        "LOG_FORMAT=json",
                        "# TODO: 待遷移",
                        "# OPENAI_MODEL=",
                        "# EXPLORATION_MODE=legacy",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )

            staging_host = Path(tmp) / ".env.staging"
            staging_host.write_text(
                "\n".join(
                    [
                        "GOOGLE_CLIENT_ID=synth-id",
                        "GOOGLE_CLIENT_SECRET=DO_NOT_LEAK_SECRET_VALUE",
                        "TEACHER_KEY_ENCRYPTION_KEYS=k1:DO_NOT_LEAK_TEACHER_KEY",
                        "ADMIN_EMAILS=DO_NOT_LEAK_ADMIN@example.edu",
                        "LOG_FORMAT=json",
                        "EXPLORATION_MODE=local-active",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )

            # 第 1–3 階段：選擇手動填入 OPENAI_MODEL + EXPLORATION_MODE，然後先停在第 3 階段
            def fake_input(prompt: str) -> str:
                if "選擇" in prompt:
                    return "3"
                if "OPENAI_MODEL:" in prompt:
                    return "gpt-4.1-mini"
                if "EXPLORATION_MODE:" in prompt:
                    return "local-active"
                if "寫入 OPENAI_MODEL" in prompt or "寫入 EXPLORATION_MODE" in prompt:
                    return "y"
                if "是否已完成上述部署" in prompt:
                    return "n"
                return ""

            outputs_collect: list[str] = []
            io_collect = wiz.WizardIO(
                input_fn=fake_input,
                output_fn=outputs_collect.append,
                style=wiz.TerminalStyle(stream=None),
            )
            rc = wiz.run_wizard(
                ["--env", "staging", "--stage", "all"],
                io=io_collect,
                repo_root=tmp_root,
            )
            self.assertEqual(rc, 0)

            updated_staging = (tmp_root / "deploy" / "staging.env").read_text(encoding="utf-8")
            self.assertIn("OPENAI_MODEL=gpt-4.1-mini", updated_staging)
            self.assertIn("EXPLORATION_MODE=local-active", updated_staging)

            # 第 4 階段 dry-run：檢查輸出絕不洩漏秘密值
            outputs_prune: list[str] = []
            io_prune = wiz.WizardIO(
                input_fn=lambda _p: "",
                output_fn=outputs_prune.append,
                style=wiz.TerminalStyle(stream=None),
            )
            rc_prune = wiz.run_wizard(
                [
                    "--env",
                    "staging",
                    "--stage",
                    "prune",
                    "--dry-run",
                    "--staging-host-file",
                    str(staging_host),
                ],
                io=io_prune,
                repo_root=tmp_root,
            )
            self.assertEqual(rc_prune, 0)
            joined = "\n".join(outputs_prune)
            self.assertIn("LOG_FORMAT", joined)
            self.assertIn("EXPLORATION_MODE", joined)
            self.assertNotIn("DO_NOT_LEAK_SECRET_VALUE", joined)
            self.assertNotIn("DO_NOT_LEAK_TEACHER_KEY", joined)
            self.assertNotIn("DO_NOT_LEAK_ADMIN@example.edu", joined)

    def test_ensure_local_sudo_skips_prompt_when_cached_and_calls_sudo_v_when_needed(self) -> None:
        io_cached = wiz.WizardIO(
            input_fn=lambda _p: self.fail("已快取時不應詢問"),
            output_fn=lambda _m: None,
            style=wiz.TerminalStyle(stream=None),
        )
        with mock.patch.object(
            wiz.subprocess,
            "run",
            return_value=subprocess.CompletedProcess(["sudo", "-n", "true"], 0),
        ) as run_mock:
            self.assertTrue(wiz.ensure_local_sudo(io_cached, "讀取 .env"))
            self.assertEqual(run_mock.call_count, 1)

        io_prompt = wiz.WizardIO(
            input_fn=lambda _p: "y",
            output_fn=lambda _m: None,
            style=wiz.TerminalStyle(stream=None),
        )
        calls: list[list[str]] = []

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            calls.append(cmd)
            if cmd == ["sudo", "-n", "true"]:
                return subprocess.CompletedProcess(cmd, 1)
            return subprocess.CompletedProcess(cmd, 0)

        with mock.patch.object(wiz.subprocess, "run", side_effect=fake_run):
            self.assertTrue(wiz.ensure_local_sudo(io_prompt, "讀取 .env"))
        self.assertEqual(calls, [["sudo", "-n", "true"], ["sudo", "-v"]])

    def test_ssh_sudo_extract_uses_stdin_never_argv_and_retries_wrong_password(self) -> None:
        prompts: list[str] = []
        outputs: list[str] = []
        passwords = iter(["wrong-pass-999", "right-pass-123"])
        io = wiz.WizardIO(
            input_fn=lambda _p: "y",
            output_fn=outputs.append,
            style=wiz.TerminalStyle(stream=None),
            password_fn=lambda p: prompts.append(p) or next(passwords),
        )

        recorded: list[tuple[list[str], str | None]] = []

        def fake_run(
            cmd: list[str],
            *,
            input: str | None = None,
            **_kwargs: object,
        ) -> subprocess.CompletedProcess[str]:
            recorded.append((cmd, input))
            if "-o" in cmd and "BatchMode=yes" in cmd:
                return subprocess.CompletedProcess(cmd, 1, "", "sudo: a password is required\n")
            if input == "wrong-pass-999\n":
                return subprocess.CompletedProcess(cmd, 1, "", "Sorry, try again.\n")
            if input == "right-pass-123\n":
                payload = json.dumps({"OPENAI_MODEL": "gpt-4.1-mini", "SMTP_HOST": "smtp.ntnu"})
                return subprocess.CompletedProcess(cmd, 0, payload, "")
            raise AssertionError(f"unexpected call: {cmd}")

        with mock.patch.object(wiz.subprocess, "run", side_effect=fake_run):
            result = wiz.ssh_extract_non_secret_env(
                "msi_cubi",
                Path("/var/lib/socrates-prod/.env"),
                {"OPENAI_MODEL", "SMTP_HOST"},
                use_sudo=True,
                io=io,
            )

        self.assertEqual(result, {"OPENAI_MODEL": "gpt-4.1-mini", "SMTP_HOST": "smtp.ntnu"})
        self.assertEqual(len(prompts), 2)
        self.assertEqual(len(recorded), 3)
        for cmd, _stdin in recorded:
            cmd_text = " ".join(cmd)
            self.assertNotIn("wrong-pass-999", cmd_text)
            self.assertNotIn("right-pass-123", cmd_text)
        joined_out = "\n".join(outputs)
        self.assertNotIn("wrong-pass-999", joined_out)
        self.assertNotIn("right-pass-123", joined_out)

    def test_local_permission_error_triggers_in_wizard_sudo_for_collect_and_prune(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp) / "repo"
            shutil.copytree(REPO_ROOT / "deploy", tmp_root / "deploy")
            prod_host = Path(tmp) / "prod.env"
            prod_host.write_text("LOG_FORMAT=json\n", encoding="utf-8")

            # Stage 2：讀檔遇到 PermissionError 時改走精靈內本機 sudo 授權與抽取
            outputs_collect: list[str] = []
            io_collect = wiz.WizardIO(
                input_fn=lambda p: "y" if "寫入" in p else "",
                output_fn=outputs_collect.append,
                style=wiz.TerminalStyle(stream=None),
            )
            prod_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.env")
            prod_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.secrets.example")
            with (
                mock.patch.object(Path, "read_text", side_effect=PermissionError("denied")),
                mock.patch.object(wiz, "ensure_local_sudo", return_value=True) as sudo_mock,
                mock.patch.object(
                    wiz,
                    "local_sudo_extract_non_secret_env",
                    return_value={"OPENAI_MODEL": "gpt-4.1-mini"},
                ) as extract_mock,
            ):
                got = wiz.collect_for_env(
                    io_collect,
                    "prod",
                    "local",
                    prod_host,
                    None,
                    prod_tpl,
                    prod_sec,
                )
            self.assertEqual(got, {"OPENAI_MODEL": "gpt-4.1-mini"})
            sudo_mock.assert_called_once()
            extract_mock.assert_called_once()

            # Stage 4：遇 PermissionError 時以 sudo 列鍵並呼叫 local_sudo_backup_and_prune
            outputs_prune: list[str] = []
            io_prune = wiz.WizardIO(
                input_fn=lambda p: "y" if "確認備份" in p else "",
                output_fn=outputs_prune.append,
                style=wiz.TerminalStyle(stream=None),
            )
            fake_bak = Path(tmp) / "prod.env.bak"
            orig_read_text = Path.read_text

            def read_text_deny_host(self_path: Path, *args: object, **kwargs: object) -> str:
                if self_path == prod_host:
                    raise PermissionError("denied")
                return orig_read_text(self_path, *args, **kwargs)

            with (
                mock.patch.object(Path, "read_text", read_text_deny_host),
                mock.patch.object(wiz, "ensure_local_sudo", return_value=True) as sudo_prune_mock,
                mock.patch.object(
                    wiz,
                    "local_sudo_list_host_keys",
                    return_value=["GOOGLE_CLIENT_SECRET", "COOKIE_SECURE", "LOG_FORMAT"],
                ) as list_mock,
                mock.patch.object(
                    wiz,
                    "local_sudo_backup_and_prune",
                    return_value=fake_bak,
                ) as prune_mock,
            ):
                rc = wiz.run_wizard(
                    ["--env", "prod", "--stage", "prune", "--prod-host-file", str(prod_host)],
                    io=io_prune,
                    repo_root=tmp_root,
                )
            self.assertEqual(rc, 0)
            self.assertGreaterEqual(sudo_prune_mock.call_count, 1)
            list_mock.assert_called_once_with(prod_host)
            prune_mock.assert_called_once()
            self.assertEqual(prune_mock.call_args.args[1], ["COOKIE_SECURE", "LOG_FORMAT"])

    def test_remote_prune_plan_and_execution_never_fetches_or_prints_values(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp) / "repo"
            shutil.copytree(REPO_ROOT / "deploy", tmp_root / "deploy")

            # dry-run 模式：只檢視鍵名、不呼叫 execute_remote_prune
            outputs_dry: list[str] = []
            io_dry = wiz.WizardIO(
                input_fn=lambda _p: "y",
                output_fn=outputs_dry.append,
                style=wiz.TerminalStyle(stream=None),
            )
            with (
                mock.patch.object(
                    wiz,
                    "ssh_list_host_keys",
                    return_value=[
                        "GOOGLE_CLIENT_SECRET",
                        "COOKIE_SECURE",
                        "SUMMARY_TRANSLATION_RETRY_SECS",
                    ],
                ) as list_mock,
                mock.patch.object(wiz, "execute_remote_prune") as exec_mock,
            ):
                rc = wiz.run_wizard(
                    ["--env", "prod", "--stage", "prune", "--ssh", "msi_cubi", "--dry-run"],
                    io=io_dry,
                    repo_root=tmp_root,
                )
            self.assertEqual(rc, 0)
            list_mock.assert_called_once()
            exec_mock.assert_not_called()
            dry_out = "\n".join(outputs_dry)
            self.assertIn("COOKIE_SECURE", dry_out)
            self.assertIn("SUMMARY_TRANSLATION_RETRY_SECS", dry_out)

            # 實際執行模式：確認後呼叫 execute_remote_prune（僅帶要刪除的啟用鍵）
            outputs_exec: list[str] = []
            io_exec = wiz.WizardIO(
                input_fn=lambda _p: "y",
                output_fn=outputs_exec.append,
                style=wiz.TerminalStyle(stream=None),
            )
            with (
                mock.patch.object(
                    wiz,
                    "ssh_list_host_keys",
                    return_value=[
                        "GOOGLE_CLIENT_SECRET",
                        "COOKIE_SECURE",
                        "SUMMARY_TRANSLATION_RETRY_SECS",
                    ],
                ),
                mock.patch.object(wiz, "execute_remote_prune", return_value=0) as exec_mock,
            ):
                rc_exec = wiz.run_wizard(
                    ["--env", "prod", "--stage", "prune", "--ssh", "msi_cubi"],
                    io=io_exec,
                    repo_root=tmp_root,
                )
            self.assertEqual(rc_exec, 0)
            exec_mock.assert_called_once_with(
                "msi_cubi",
                Path("/var/lib/socrates-prod/.env"),
                ["COOKIE_SECURE"],
                "prod",
                True,
            )

    def test_prune_removes_retired_host_ai_vars_without_leaking_values(self) -> None:
        prod_tpl = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.env")
        prod_sec = wiz.load_template_file(REPO_ROOT / "deploy" / "prod.secrets.example")

        retired_keys = [
            "OPENAI_MODEL",
            "OPENAI_FALLBACK_MODELS",
            "OPENAI_REASONING_EFFORT",
            "OPENAI_API_KEY",
            "OPENAI_API_KEYS",
            "OPENAI_API_KEYS_FILE",
        ]
        host_raw = (
            "\n".join(
                [
                    "GOOGLE_CLIENT_SECRET=DO_NOT_LEAK_CLIENT_SECRET",
                    "COOKIE_SECURE=true",
                    "OPENAI_MODEL=gpt-4.1-mini",
                    "OPENAI_FALLBACK_MODELS=gpt-4o-mini",
                    "OPENAI_REASONING_EFFORT=high",
                    "OPENAI_API_KEY=DO_NOT_LEAK_RETIRED_API_KEY",
                    "OPENAI_API_KEYS=DO_NOT_LEAK_RETIRED_API_KEYS",
                    "OPENAI_API_KEYS_FILE=/run/secrets/openai_keys",
                    "SUMMARY_TRANSLATION_RETRY_SECS=60",
                    "CUSTOM_UNKNOWN_VAR=keep-me",
                ]
            )
            + "\n"
        )

        plan = wiz.plan_host_prune(host_raw, prod_tpl, prod_sec)
        self.assertEqual(plan.remove, ["COOKIE_SECURE"])
        self.assertEqual(plan.remove_retired, retired_keys)
        self.assertEqual(plan.all_remove, ["COOKIE_SECURE", *retired_keys])
        for key in retired_keys:
            self.assertNotIn(key, plan.keep_unknown)

        pruned = wiz.render_pruned_host_env(host_raw, plan.all_remove)
        self.assertNotIn("COOKIE_SECURE=", pruned)
        for key in retired_keys:
            self.assertNotIn(f"{key}=", pruned)
        self.assertIn("GOOGLE_CLIENT_SECRET=DO_NOT_LEAK_CLIENT_SECRET", pruned)
        self.assertIn("SUMMARY_TRANSLATION_RETRY_SECS=60", pruned)
        self.assertIn("CUSTOM_UNKNOWN_VAR=keep-me", pruned)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_root = Path(tmp) / "repo"
            shutil.copytree(REPO_ROOT / "deploy", tmp_root / "deploy")
            prod_host = Path(tmp) / ".env"
            prod_host.write_text(host_raw, encoding="utf-8")

            # 本機 --stage prune --dry-run：顯示已淘汰鍵名但絕不洩漏值
            outputs_local: list[str] = []
            io_local = wiz.WizardIO(
                input_fn=lambda _p: "",
                output_fn=outputs_local.append,
                style=wiz.TerminalStyle(stream=None),
            )
            rc_local = wiz.run_wizard(
                [
                    "--env",
                    "prod",
                    "--stage",
                    "prune",
                    "--dry-run",
                    "--prod-host-file",
                    str(prod_host),
                ],
                io=io_local,
                repo_root=tmp_root,
            )
            self.assertEqual(rc_local, 0)
            local_out = "\n".join(outputs_local)
            for key in retired_keys:
                self.assertIn(key, local_out)
            self.assertNotIn("DO_NOT_LEAK_RETIRED_API_KEY", local_out)
            self.assertNotIn("DO_NOT_LEAK_RETIRED_API_KEYS", local_out)
            self.assertNotIn("DO_NOT_LEAK_CLIENT_SECRET", local_out)

            # 遠端 --stage prune --ssh：透過 ssh_list_host_keys 回傳時一併傳給 execute_remote_prune
            outputs_ssh: list[str] = []
            io_ssh = wiz.WizardIO(
                input_fn=lambda _p: "y",
                output_fn=outputs_ssh.append,
                style=wiz.TerminalStyle(stream=None),
            )
            with (
                mock.patch.object(
                    wiz,
                    "ssh_list_host_keys",
                    return_value=[
                        "GOOGLE_CLIENT_SECRET",
                        "COOKIE_SECURE",
                        "OPENAI_MODEL",
                        "OPENAI_API_KEY",
                    ],
                ),
                mock.patch.object(wiz, "execute_remote_prune", return_value=0) as exec_mock,
            ):
                rc_ssh = wiz.run_wizard(
                    ["--env", "prod", "--stage", "prune", "--ssh", "msi_cubi"],
                    io=io_ssh,
                    repo_root=tmp_root,
                )
            self.assertEqual(rc_ssh, 0)
            exec_mock.assert_called_once_with(
                "msi_cubi",
                Path("/var/lib/socrates-prod/.env"),
                ["COOKIE_SECURE", "OPENAI_MODEL", "OPENAI_API_KEY"],
                "prod",
                True,
            )

            # 略過遠端列鍵時的 fallback（dry-run）：包含已淘汰 AI 鍵且不含機密鍵
            answers = iter(["y", "n"])
            outputs_fallback: list[str] = []
            io_fallback = wiz.WizardIO(
                input_fn=lambda _p: next(answers, "n"),
                output_fn=outputs_fallback.append,
                style=wiz.TerminalStyle(stream=None),
            )
            rc_fb = wiz.run_wizard(
                ["--env", "prod", "--stage", "prune", "--ssh", "msi_cubi", "--dry-run"],
                io=io_fallback,
                repo_root=tmp_root,
            )
            self.assertEqual(rc_fb, 0)
            fb_out = "\n".join(outputs_fallback)
            self.assertIn("OPENAI_MODEL", fb_out)
            self.assertIn("OPENAI_API_KEY", fb_out)
            self.assertNotIn("GOOGLE_CLIENT_SECRET", fb_out)


if __name__ == "__main__":
    unittest.main()
