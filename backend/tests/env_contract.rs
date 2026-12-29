mod common;

use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

use regex::Regex;
use socrates_chat_backend::config::Config;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvKind {
    /// 非機密執行期設定：由進版控的 `deploy/prod.env` 與 `deploy/staging.env` 管理。
    Config,
    /// 機密或個資：只存於主機 `.env` / `.env.staging`，由 `deploy/*.secrets.example` 記錄。
    Secret { prod_only: bool },
    /// 由 Compose 注入的容器拓樸或部署標記（`DATABASE_URL`、`RUN_MIGRATIONS`、`GIT_COMMIT`）。
    ComposeInjected,
    /// 已淘汰或只用於離線評估／範例工具的環境變數，執行期後端不依賴。
    OfflineOrRetired,
}

const ENV_MANIFEST: &[(&str, EnvKind)] = &[
    // ---- Config（進版控，deploy/{prod,staging}.env） ----
    ("AI_FIRST_TOKEN_TIMEOUT_SECS", EnvKind::Config),
    ("AI_TOTAL_TIMEOUT_SECS", EnvKind::Config),
    ("AI_USAGE_MAX", EnvKind::Config),
    ("AI_USAGE_WINDOW_SECS", EnvKind::Config),
    ("API_MAX_CONCURRENT", EnvKind::Config),
    ("API_RATE_IP_BURST", EnvKind::Config),
    ("API_RATE_IP_PER_SECOND", EnvKind::Config),
    ("API_RATE_USER_BURST", EnvKind::Config),
    ("API_RATE_USER_PER_SECOND", EnvKind::Config),
    ("APP_BASE_URL", EnvKind::Config),
    ("ARGUMENT_TREE_TIMEOUT_SECS", EnvKind::Config),
    ("BOOK_DIGEST_MODEL", EnvKind::Config),
    ("BOOK_EMBEDDING_MODEL", EnvKind::Config),
    ("BOOK_OPENAI_WEB_SEARCH_MODEL", EnvKind::Config),
    ("BOOK_RECOMMENDATION_DIAGNOSTICS", EnvKind::Config),
    ("BOOK_RECOMMENDATION_LOOKUP", EnvKind::Config),
    ("BOOK_RECOMMENDATION_PROPOSALS", EnvKind::Config),
    ("BOOK_RECOMMENDATION_SHARED_VERIFICATION", EnvKind::Config),
    ("BOOK_RECOMMENDATION_WEB_VERIFICATION", EnvKind::Config),
    ("BOOK_VERIFICATION_CACHE_TTL_SECS", EnvKind::Config),
    ("CASCADE_MAX_SESSIONS", EnvKind::Config),
    ("CASCADE_REALTIME_URL", EnvKind::Config),
    ("COOKIE_SECURE", EnvKind::Config),
    ("DATABASE_MAX_CONNECTIONS", EnvKind::Config),
    ("DEMO_MODE", EnvKind::Config),
    ("EXPLORATION_ACTIVE_CLASSROOMS", EnvKind::Config),
    ("EXPLORATION_ASYNC_REPAIR", EnvKind::Config),
    ("EXPLORATION_CONCEPTS", EnvKind::Config),
    ("EXPLORATION_DYNAMIC_ALL", EnvKind::Config),
    ("EXPLORATION_LEDGER_MODEL", EnvKind::Config),
    ("EXPLORATION_MODE", EnvKind::Config),
    ("EXPLORATION_PARAMETERS_JSON", EnvKind::Config),
    ("EXPLORATION_STAGING_UNLOCK", EnvKind::Config),
    ("EXPLORATION_STRATEGY_AB_SEMANTIC_PERCENT", EnvKind::Config),
    ("EXPLORATION_STRATEGY_MAX_CANDIDATES", EnvKind::Config),
    ("EXPLORATION_STRATEGY_MODE", EnvKind::Config),
    ("EXPLORATION_STRATEGY_TEST_LANGUAGE", EnvKind::Config),
    ("EXPLORATION_STRUCTURED_OUTPUT", EnvKind::Config),
    ("EXPLORATION_VIEW_ENABLED", EnvKind::Config),
    ("FRONTEND_DIR", EnvKind::Config),
    ("GOOGLE_REDIRECT_URL", EnvKind::Config),
    ("INTERNAL_LISTEN_ADDR", EnvKind::Config),
    ("LANGUAGE_GUARD_MAX_FOREIGN_SHARE", EnvKind::Config),
    ("LANGUAGE_GUARD_MAX_RETRIES", EnvKind::Config),
    ("LANGUAGE_GUARD_WINDOW_UNITS", EnvKind::Config),
    ("LISTEN_ADDR", EnvKind::Config),
    ("LOGIN_RATE_BURST", EnvKind::Config),
    ("LOGIN_RATE_REPLENISH_SECS", EnvKind::Config),
    ("LOG_FORMAT", EnvKind::Config),
    ("LOG_SPAN_EVENTS", EnvKind::Config),
    ("MAX_TURNS", EnvKind::Config),
    ("MONITORED_SERVICES", EnvKind::Config),
    ("OFF_TOPIC_DETECTION_ENABLED", EnvKind::Config),
    ("OFF_TOPIC_GEMINI_DECISIONS_MODEL", EnvKind::Config),
    ("OFF_TOPIC_OPENAI_DECISIONS_MODEL", EnvKind::Config),
    ("OFF_TOPIC_THRESHOLD", EnvKind::Config),
    ("OFF_TOPIC_TIMEOUT_MS", EnvKind::Config),
    ("OPENAI_BASE_URL", EnvKind::Config),
    ("OPENAI_STT_BASE_URL", EnvKind::Config),
    ("OPENAI_STT_MODEL", EnvKind::Config),
    ("OPENAI_TTS_BASE_URL", EnvKind::Config),
    ("OPENAI_TTS_FALLBACK_MODEL", EnvKind::Config),
    ("OPENAI_TTS_MODEL", EnvKind::Config),
    ("OPENAI_TTS_VOICE", EnvKind::Config),
    ("ORT_DYLIB_PATH", EnvKind::Config),
    ("REQUEST_TIMEOUT_SECS", EnvKind::Config),
    ("RUST_LOG", EnvKind::Config),
    ("SERVICE_PROBE_INTERVAL_SECS", EnvKind::Config),
    ("SMTP_FROM", EnvKind::Config),
    ("SMTP_HOST", EnvKind::Config),
    ("SMTP_PORT", EnvKind::Config),
    ("SMTP_SECURITY", EnvKind::Config),
    ("SUMMARY_TRANSLATION_RETRY_SECS", EnvKind::Config),
    ("TRACE_SAMPLE_PERCENT", EnvKind::Config),
    ("TRACE_SLOW_MS", EnvKind::Config),
    ("TRUSTED_PROXIES", EnvKind::Config),
    ("VOICE_ASR_MODEL", EnvKind::Config),
    ("VOICE_ASR_URL", EnvKind::Config),
    ("VOICE_MAX_SESSIONS", EnvKind::Config),
    ("VOICE_NODE_ALLOW_INSECURE_HTTP", EnvKind::Config),
    ("VOICE_NODE_URL", EnvKind::Config),
    ("VOICE_TTS_MODEL", EnvKind::Config),
    ("VOICE_TTS_URL", EnvKind::Config),
    ("VOICE_TTS_VOICE", EnvKind::Config),
    ("VOICE_TURN_MODEL", EnvKind::Config),
    ("VOICE_VAD_MODEL", EnvKind::Config),
    ("WRAP_UP_TURN", EnvKind::Config),
    // ---- Secret（只存主機端 .env / .env.staging） ----
    ("ADMIN_EMAILS", EnvKind::Secret { prod_only: false }),
    (
        "ADMIN_INITIAL_PASSWORD",
        EnvKind::Secret { prod_only: false },
    ),
    (
        "BOOK_OPENAI_WEB_SEARCH_API_KEY",
        EnvKind::Secret { prod_only: false },
    ),
    ("BRAVE_SEARCH_API_KEY", EnvKind::Secret { prod_only: false }),
    (
        "BRAVE_SEARCH_API_KEY_2",
        EnvKind::Secret { prod_only: false },
    ),
    ("CASCADE_LLM_TOKEN", EnvKind::Secret { prod_only: true }),
    ("COMPLAINT_TO", EnvKind::Secret { prod_only: true }),
    ("GOOGLE_API_KEY", EnvKind::Secret { prod_only: false }),
    ("GOOGLE_BOOKS_API_KEY", EnvKind::Secret { prod_only: false }),
    ("GOOGLE_CLIENT_ID", EnvKind::Secret { prod_only: false }),
    ("GOOGLE_CLIENT_SECRET", EnvKind::Secret { prod_only: false }),
    (
        "GOOGLE_TRANSLATION_API_KEY",
        EnvKind::Secret { prod_only: false },
    ),
    ("METRICS_TOKEN", EnvKind::Secret { prod_only: false }),
    ("SMTP_PASSWORD", EnvKind::Secret { prod_only: true }),
    ("SMTP_USERNAME", EnvKind::Secret { prod_only: true }),
    (
        "TEACHER_KEY_ENCRYPTION_KEYS",
        EnvKind::Secret { prod_only: false },
    ),
    ("VOICE_NODE_TOKEN", EnvKind::Secret { prod_only: false }),
    // ---- ComposeInjected ----
    ("DATABASE_URL", EnvKind::ComposeInjected),
    ("GIT_COMMIT", EnvKind::ComposeInjected),
    ("RUN_MIGRATIONS", EnvKind::ComposeInjected),
    // ---- OfflineOrRetired ----
    ("ANNOTATION_BASE_URL", EnvKind::OfflineOrRetired),
    ("ANNOTATION_MODEL", EnvKind::OfflineOrRetired),
    ("ANNOTATION_REASONING_EFFORT", EnvKind::OfflineOrRetired),
    ("ANNOTATION_TIMEOUT_SECS", EnvKind::OfflineOrRetired),
    ("CASE", EnvKind::OfflineOrRetired),
    ("EVAL_JUDGE_MODEL", EnvKind::OfflineOrRetired),
    ("OPENAI_API_KEY", EnvKind::OfflineOrRetired),
    ("OPENAI_API_KEYS", EnvKind::OfflineOrRetired),
    ("OPENAI_API_KEYS_FILE", EnvKind::OfflineOrRetired),
    ("OPENAI_FALLBACK_MODELS", EnvKind::OfflineOrRetired),
    ("OPENAI_MODEL", EnvKind::OfflineOrRetired),
    ("OPENAI_REASONING_EFFORT", EnvKind::OfflineOrRetired),
    ("PARAMETERS", EnvKind::OfflineOrRetired),
    ("R31_JOB", EnvKind::OfflineOrRetired),
];

/// `.env.example` 中屬於 compose／外圍工具／離線評審、但後端執行期不會直接讀取的變數。
const NON_SERVER_EXAMPLE_VARS: &[&str] = &[
    "CASCADE_HF_CACHE",
    "CASCADE_LLM_BASE_URL",
    "COMPOSE_PROFILES",
    "OPENAI_JUDGE_MODEL",
    "PROXY_PORT",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// 略過 `#[cfg(test)]` 區塊，避免測試專用的假環境變數混入正式程式碼掃描結果。
fn strip_cfg_test(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;

    while i < bytes.len() {
        if src[i..].starts_with("#[cfg(test)]") {
            let mut j = i + "#[cfg(test)]".len();
            let mut depth = 0usize;
            let mut started = false;
            while j < bytes.len() {
                if bytes[j] == b'/' && j + 1 < bytes.len() && bytes[j + 1] == b'/' {
                    while j < bytes.len() && bytes[j] != b'\n' {
                        j += 1;
                    }
                    continue;
                }
                if bytes[j] == b'"' {
                    j += 1;
                    while j < bytes.len() {
                        if bytes[j] == b'\\' {
                            j += 2;
                            continue;
                        }
                        if bytes[j] == b'"' {
                            j += 1;
                            break;
                        }
                        j += 1;
                    }
                    continue;
                }
                if bytes[j] == b'{' {
                    depth += 1;
                    started = true;
                } else if bytes[j] == b'}' && started {
                    depth -= 1;
                    if depth == 0 {
                        j += 1;
                        break;
                    }
                } else if bytes[j] == b';' && !started {
                    j += 1;
                    break;
                }
                j += 1;
            }
            i = j;
            continue;
        }
        let ch = src[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn scan_env_vars_in_source(src: &str) -> BTreeSet<String> {
    let cleaned = strip_cfg_test(src);
    let call_re = Regex::new(
        r#"(?s)\b(?:var|var_os|required|optional_env|non_empty_env|trimmed_env|utf8_env|parse_or|strategy_env|read|text|whole_number)\s*(?:::<[^>]+>)?\s*\(\s*"([A-Z][A-Z0-9_]+)""#,
    )
    .unwrap();
    let mut found = BTreeSet::new();
    for cap in call_re.captures_iter(&cleaned) {
        found.insert(cap[1].to_string());
    }

    let lit_re = Regex::new(r#""([A-Z][A-Z0-9_]+)""#).unwrap();
    for fn_name in ["fn retired_key_variables", "fn retired_host_ai_variables"] {
        if let Some(start) = cleaned.find(fn_name)
            && let Some(body_rel) = cleaned[start..].find('{')
        {
            let body_start = start + body_rel;
            if let Some(body_end) = cleaned[body_start..].find('}') {
                let body = &cleaned[body_start..=body_start + body_end];
                for cap in lit_re.captures_iter(body) {
                    found.insert(cap[1].to_string());
                }
            }
        }
    }

    found
}

#[derive(Debug)]
struct EnvTemplate {
    active: BTreeMap<String, String>,
    commented: BTreeSet<String>,
    duplicate_active: Vec<String>,
}

impl EnvTemplate {
    fn all_declared(&self) -> BTreeSet<String> {
        self.active
            .keys()
            .cloned()
            .chain(self.commented.iter().cloned())
            .collect()
    }
}

fn parse_env_template(path: &Path) -> EnvTemplate {
    let content = fs::read_to_string(path).unwrap_or_else(|e| panic!("讀取失敗 {path:?}: {e}"));
    let active_re = Regex::new(r"^([A-Z][A-Z0-9_]*)=(.*)$").unwrap();
    let commented_re = Regex::new(r"^#\s*([A-Z][A-Z0-9_]*)=").unwrap();

    let mut active = BTreeMap::new();
    let mut commented = BTreeSet::new();
    let mut duplicate_active = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cap) = active_re.captures(trimmed) {
            let key = cap[1].to_string();
            let val = cap[2].to_string();
            if active.insert(key.clone(), val).is_some() {
                duplicate_active.push(key);
            }
        } else if let Some(cap) = commented_re.captures(trimmed) {
            commented.insert(cap[1].to_string());
        }
    }

    EnvTemplate {
        active,
        commented,
        duplicate_active,
    }
}

fn manifest_map() -> BTreeMap<&'static str, EnvKind> {
    let mut map = BTreeMap::new();
    for &(name, kind) in ENV_MANIFEST {
        assert!(
            map.insert(name, kind).is_none(),
            "ENV_MANIFEST 出現重複項目：{name}"
        );
    }
    map
}

#[test]
fn scanner_extracts_multiline_and_skips_cfg_test() {
    let sample = r#"
pub fn load() {
    let a = parse_or::<bool>(
        "FOO_BAR",
        false,
    );
    let b = std::env::var("BAZ_QUX");
    let c = text("QUUX_CORGE");
}

#[cfg(test)]
mod tests {
    #[test]
    fn inside_test() {
        let _ = std::env::var("TEST_ONLY_ENV_VAR");
        let _ = "{";
    }
}
"#;
    let found = scan_env_vars_in_source(sample);
    assert_eq!(
        found,
        BTreeSet::from([
            "BAZ_QUX".to_string(),
            "FOO_BAR".to_string(),
            "QUUX_CORGE".to_string(),
        ])
    );
}

#[test]
fn backend_env_vars_match_manifest() {
    let files = common::rust_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    let mut actual = BTreeSet::new();
    for file in files {
        let src = fs::read_to_string(&file).unwrap();
        actual.extend(scan_env_vars_in_source(&src));
    }

    let expected: BTreeSet<String> = manifest_map().keys().map(|s| (*s).to_string()).collect();
    let missing_from_manifest: Vec<_> = actual.difference(&expected).collect();
    let stale_in_manifest: Vec<_> = expected.difference(&actual).collect();

    assert!(
        missing_from_manifest.is_empty() && stale_in_manifest.is_empty(),
        "backend/src 與 ENV_MANIFEST 不一致；缺少={missing_from_manifest:?}，多餘={stale_in_manifest:?}"
    );
}

#[test]
fn env_example_covers_all_runtime_vars() {
    let root = repo_root();
    let template = parse_env_template(&root.join(".env.example"));
    assert!(
        template.duplicate_active.is_empty(),
        ".env.example 有重複的啟用鍵：{:?}",
        template.duplicate_active
    );

    let declared = template.all_declared();
    let manifest = manifest_map();
    let non_server: BTreeSet<&str> = NON_SERVER_EXAMPLE_VARS.iter().copied().collect();

    let missing: Vec<_> = manifest
        .iter()
        .filter(|(_, kind)| !matches!(kind, EnvKind::OfflineOrRetired))
        .map(|(name, _)| *name)
        .filter(|name| !declared.contains(*name))
        .collect();
    assert!(
        missing.is_empty(),
        ".env.example 缺少執行期環境變數：{missing:?}"
    );

    let unknown: Vec<_> = declared
        .iter()
        .filter(|name| !manifest.contains_key(name.as_str()) && !non_server.contains(name.as_str()))
        .collect();
    assert!(
        unknown.is_empty(),
        ".env.example 出現未登錄的變數（請檢查是否過時或補進清單）：{unknown:?}"
    );
}

#[test]
fn deploy_env_files_cover_all_config_and_forbid_secrets() {
    let root = repo_root();
    let manifest = manifest_map();
    let config_vars: BTreeSet<&str> = manifest
        .iter()
        .filter(|(_, kind)| matches!(kind, EnvKind::Config))
        .map(|(name, _)| *name)
        .collect();
    let secret_vars: BTreeSet<&str> = manifest
        .iter()
        .filter(|(_, kind)| matches!(kind, EnvKind::Secret { .. }))
        .map(|(name, _)| *name)
        .collect();

    for rel in ["deploy/prod.env", "deploy/staging.env"] {
        let path = root.join(rel);
        let parsed = parse_env_template(&path);
        assert!(
            parsed.duplicate_active.is_empty(),
            "{rel} 有重複的啟用鍵：{:?}",
            parsed.duplicate_active
        );

        let mut dotenvy_pairs = BTreeMap::new();
        for item in
            dotenvy::from_path_iter(&path).unwrap_or_else(|e| panic!("dotenvy 無法讀取 {rel}: {e}"))
        {
            let (k, v) = item.unwrap_or_else(|e| panic!("dotenvy 解析 {rel} 失敗: {e}"));
            dotenvy_pairs.insert(k, v);
        }
        assert_eq!(
            dotenvy_pairs.len(),
            parsed.active.len(),
            "{rel} 的 dotenvy 解析鍵數與預期不符"
        );

        let declared = parsed.all_declared();
        let missing_config: Vec<_> = config_vars
            .iter()
            .filter(|name| !declared.contains(**name))
            .collect();
        assert!(
            missing_config.is_empty(),
            "{rel} 缺少 Config 變數：{missing_config:?}"
        );

        let non_config: Vec<_> = declared
            .iter()
            .filter(|name| !config_vars.contains(name.as_str()))
            .collect();
        assert!(
            non_config.is_empty(),
            "{rel} 包含非 Config 變數（機密、Compose 注入或過時項目）：{non_config:?}"
        );

        let active_secrets: Vec<_> = parsed
            .active
            .keys()
            .filter(|name| secret_vars.contains(name.as_str()))
            .collect();
        assert!(
            active_secrets.is_empty(),
            "{rel} 不可包含啟用的機密變數：{active_secrets:?}"
        );
    }

    // 正式環境安全不變量檢查
    let prod = parse_env_template(&root.join("deploy/prod.env"));
    assert_eq!(
        prod.active.get("COOKIE_SECURE").map(String::as_str),
        Some("true")
    );
    assert_eq!(
        prod.active.get("DEMO_MODE").map(String::as_str),
        Some("false")
    );
    assert_eq!(
        prod.active
            .get("EXPLORATION_STAGING_UNLOCK")
            .map(String::as_str),
        Some("false")
    );
    assert_eq!(
        prod.active
            .get("BOOK_RECOMMENDATION_DIAGNOSTICS")
            .map(String::as_str),
        Some("false")
    );
    assert!(
        prod.active
            .get("TRUSTED_PROXIES")
            .is_some_and(|v| !v.trim().is_empty()),
        "deploy/prod.env 必須設定非空的 TRUSTED_PROXIES"
    );
    assert!(
        prod.active
            .get("APP_BASE_URL")
            .is_some_and(|v| v.starts_with("https://")),
        "deploy/prod.env 的 APP_BASE_URL 必須為 https://"
    );

    // 檢查各版控 compose 檔沒有硬編碼機密變數
    let secret_assign_re = Regex::new(r"^\s*([A-Z][A-Z0-9_]*)\s*[:=]\s*(.+)$").unwrap();
    for rel in [
        "docker-compose.yml",
        "docker-compose.msi-prod.yml",
        "docker-compose.staging.yml",
        "docker-compose.intel.yml",
        "docker-compose.tunnel.yml",
    ] {
        let text = fs::read_to_string(root.join(rel)).unwrap();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }
            if let Some(cap) = secret_assign_re.captures(trimmed) {
                let key = &cap[1];
                let val = cap[2].trim();
                if secret_vars.contains(key) && !val.starts_with("${") {
                    panic!("{rel} 不可硬編碼機密變數 {key}");
                }
            }
        }
    }
}

#[test]
fn deploy_secret_examples_cover_all_secrets() {
    let root = repo_root();
    let manifest = manifest_map();

    let prod_secrets = parse_env_template(&root.join("deploy/prod.secrets.example"));
    let prod_declared = prod_secrets.all_declared();
    let missing_prod: Vec<_> = manifest
        .iter()
        .filter(|(_, kind)| matches!(kind, EnvKind::Secret { .. }))
        .map(|(name, _)| *name)
        .filter(|name| !prod_declared.contains(*name))
        .collect();
    assert!(
        missing_prod.is_empty(),
        "deploy/prod.secrets.example 缺少機密變數：{missing_prod:?}"
    );
    assert!(
        prod_declared.contains("CLOUDFLARE_TUNNEL_TOKEN"),
        "deploy/prod.secrets.example 應記錄 CLOUDFLARE_TUNNEL_TOKEN"
    );

    let staging_secrets = parse_env_template(&root.join("deploy/staging.secrets.example"));
    let staging_declared = staging_secrets.all_declared();
    let missing_staging: Vec<_> = manifest
        .iter()
        .filter(|(_, kind)| matches!(kind, EnvKind::Secret { prod_only: false }))
        .map(|(name, _)| *name)
        .filter(|name| !staging_declared.contains(*name))
        .collect();
    assert!(
        missing_staging.is_empty(),
        "deploy/staging.secrets.example 缺少 staging 機密變數：{missing_staging:?}"
    );

    let prod_only_in_staging: Vec<_> = manifest
        .iter()
        .filter(|(_, kind)| matches!(kind, EnvKind::Secret { prod_only: true }))
        .map(|(name, _)| *name)
        .filter(|name| staging_secrets.active.contains_key(*name))
        .collect();
    assert!(
        prod_only_in_staging.is_empty(),
        "deploy/staging.secrets.example 不應啟用正式專用機密：{prod_only_in_staging:?}"
    );
}

#[test]
fn compose_files_bind_deploy_env_after_secrets_and_inject_topology() {
    let root = repo_root();

    let prod_compose = fs::read_to_string(root.join("docker-compose.msi-prod.yml")).unwrap();
    assert!(
        prod_compose.contains("env_file: !override"),
        "docker-compose.msi-prod.yml 必須使用 env_file: !override 覆蓋基礎檔案"
    );
    let prod_secret_idx = prod_compose
        .find("path: .env")
        .expect("docker-compose.msi-prod.yml 必須先掛載 .env");
    let prod_env_idx = prod_compose
        .find("path: deploy/prod.env")
        .expect("docker-compose.msi-prod.yml 必須掛載 deploy/prod.env");
    assert!(
        prod_secret_idx < prod_env_idx,
        "docker-compose.msi-prod.yml 必須先載入 .env 再載入 deploy/prod.env"
    );
    assert!(
        prod_compose.contains("environment: !override"),
        "docker-compose.msi-prod.yml 必須使用 environment: !override 避免空插值覆寫 deploy/prod.env"
    );
    for required_line in [
        "DATABASE_URL:",
        "RUN_MIGRATIONS:",
        "GIT_COMMIT: ${APP_IMAGE_TAG}",
    ] {
        assert!(
            prod_compose.contains(required_line),
            "docker-compose.msi-prod.yml 缺少 {required_line}"
        );
    }
    for banned in ["${APP_PUBLIC_URL:?", "${TRUSTED_PROXIES:?"] {
        assert!(
            !prod_compose.contains(banned),
            "docker-compose.msi-prod.yml 不應再要求主機設定 {banned}"
        );
    }

    let staging_compose = fs::read_to_string(root.join("docker-compose.staging.yml")).unwrap();
    let staging_secret_idx = staging_compose
        .find("path: .env.staging")
        .expect("docker-compose.staging.yml 必須先掛載 .env.staging");
    let staging_env_idx = staging_compose
        .find("path: deploy/staging.env")
        .expect("docker-compose.staging.yml 必須掛載 deploy/staging.env");
    assert!(
        staging_secret_idx < staging_env_idx,
        "docker-compose.staging.yml 必須先載入 .env.staging 再載入 deploy/staging.env"
    );
    for required_line in [
        "DATABASE_URL:",
        "RUN_MIGRATIONS:",
        "DEMO_MODE:",
        "GIT_COMMIT: ${STAGING_APP_IMAGE_TAG}",
    ] {
        assert!(
            staging_compose.contains(required_line),
            "docker-compose.staging.yml 缺少 {required_line}"
        );
    }

    // 確認基礎 docker-compose.yml 不再保留空的 ${VAR:-} 覆寫（會蓋掉 env_file）
    let base_compose = fs::read_to_string(root.join("docker-compose.yml")).unwrap();
    let empty_passthrough_re =
        Regex::new(r"^\s*([A-Z][A-Z0-9_]*):\s*\$\{[A-Z0-9_]+:-\}\s*$").unwrap();
    let manifest = manifest_map();
    for line in base_compose.lines() {
        if let Some(cap) = empty_passthrough_re.captures(line) {
            let key = &cap[1];
            if matches!(manifest.get(key), Some(EnvKind::Config)) && key != "MONITORED_SERVICES" {
                panic!("docker-compose.yml 不應以空插值 ${{VAR:-}} 覆蓋 {key}");
            }
        }
    }
}

#[test]
fn deploy_env_files_boot_config_from_env() {
    const CHILD_ENV: &str = "SOCRATES_ENV_CONTRACT_BOOT_TARGET";

    if let Ok(target) = env::var(CHILD_ENV) {
        let cfg = Config::from_env()
            .unwrap_or_else(|e| panic!("{target} 載入 Config::from_env() 失敗: {e}"));
        match target.as_str() {
            "prod" => {
                assert_eq!(cfg.app_base_url, "https://se3socrateschat.ntnu.cc");
                assert_eq!(cfg.openai_model, "");
                assert!(cfg.cookie_secure);
                assert!(!cfg.demo_mode);
                assert!(!cfg.trusted_proxies.is_empty());
                assert_eq!(cfg.monitored_services.len(), 2);
                assert!(cfg.internal_listen_addr.is_some());
                assert_eq!(
                    cfg.voice_direct.vad_model.as_deref(),
                    Some("/models/silero_vad.onnx")
                );
            }
            "staging" => {
                assert_eq!(cfg.app_base_url, "https://staging.se3socrateschat.ntnu.cc");
                assert_eq!(cfg.openai_model, "");
                assert!(cfg.cookie_secure);
                assert!(!cfg.demo_mode);
                assert!(!cfg.trusted_proxies.is_empty());
                assert!(cfg.internal_listen_addr.is_some());
                assert_eq!(
                    cfg.voice_direct.vad_model.as_deref(),
                    Some("/models/silero_vad.onnx")
                );
            }
            other => panic!("未知的測試目標：{other}"),
        }
        return;
    }

    let root = repo_root();
    for (target, rel) in [
        ("prod", "deploy/prod.env"),
        ("staging", "deploy/staging.env"),
    ] {
        let mut command = Command::new(env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "deploy_env_files_boot_config_from_env",
                "--nocapture",
            ])
            .env_clear()
            .env(CHILD_ENV, target)
            .env(
                "DATABASE_URL",
                "postgres://synthetic:synthetic@localhost:5432/synthetic",
            )
            .env("GOOGLE_CLIENT_ID", "synthetic-client-id")
            .env("GOOGLE_CLIENT_SECRET", "synthetic-client-secret");

        for item in dotenvy::from_path_iter(root.join(rel)).unwrap() {
            let (k, v) = item.unwrap();
            command.env(k, v);
        }

        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{rel} 無法啟動 Config::from_env(): stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
