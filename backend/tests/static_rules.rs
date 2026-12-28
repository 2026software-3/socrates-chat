#[path = "common/logs.rs"]
mod logs;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

use socrates_chat_backend::{
    AppState, LONG_RUNNING_ROUTES,
    ai::{
        genai_provider::AdapterKind,
        providers::{find, providers},
    },
    mail::{Security, SmtpConfig},
    observability::{diagnostics, logging, telemetry, trace_spans},
    openapi,
};

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Find the byte index right after the matching `}` for the first `{` in `block`,
/// ignoring braces inside string/raw-string/char literals and comments.
fn matching_brace_end(block: &str) -> usize {
    let b = block.as_bytes();
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut i = 0;
    while i < b.len() && b[i] != b'{' {
        i += 1;
    }
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                i += 2;
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                let mut comment_depth = 1usize;
                while i + 1 < b.len() && comment_depth > 0 {
                    if b[i] == b'/' && b[i + 1] == b'*' {
                        comment_depth += 1;
                        i += 2;
                    } else if b[i] == b'*' && b[i + 1] == b'/' {
                        comment_depth -= 1;
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                continue;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'r' if i == 0 || !is_ident(b[i - 1]) => {
                let hashes = b[i + 1..].iter().take_while(|&&c| c == b'#').count();
                if b.get(i + 1 + hashes) == Some(&b'"') {
                    let close = format!("\"{}", "#".repeat(hashes));
                    let body = i + 2 + hashes;
                    i = block[body..]
                        .find(&close)
                        .map_or(b.len(), |n| body + n + close.len() - 1);
                }
            }
            b'\'' => {
                if b.get(i + 1) == Some(&b'\\') {
                    i += 3;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                } else if let Some(c) = block[i + 1..].chars().next()
                    && b.get(i + 1 + c.len_utf8()) == Some(&b'\'')
                {
                    i += c.len_utf8() + 1;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// Returns `(base_line_number_1_based, slice)` for every `#[cfg(test)]` block in `src`.
fn extract_cfg_test_blocks(src: &str) -> Vec<(usize, &str)> {
    let mut blocks = Vec::new();
    let mut offset = 0;
    while let Some(rel) = src[offset..].find("#[cfg(test)]") {
        let start = offset + rel;
        let rest = &src[start..];
        let brace = rest.find('{');
        let semi = rest.find(';');
        match (semi, brace) {
            (Some(s), Some(b)) if s < b => {
                // External module declaration like `#[cfg(test)] mod tests;`
                offset = start + s + 1;
            }
            (Some(s), None) => {
                offset = start + s + 1;
            }
            (_, Some(_)) => {
                let end = start + matching_brace_end(rest);
                let line = src[..start].bytes().filter(|&c| c == b'\n').count() + 1;
                blocks.push((line, &src[start..end]));
                offset = end;
            }
            (None, None) => break,
        }
    }
    blocks
}

fn without_cfg_test_blocks(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(at) = rest.find("#[cfg(test)]") {
        out.push_str(&rest[..at]);
        let block = &rest[at..];
        let brace = block.find('{');
        let semi = block.find(';');
        let end = match (semi, brace) {
            (Some(s), Some(b)) if s < b => s + 1,
            (Some(s), None) => s + 1,
            _ => matching_brace_end(block),
        };
        rest = &block[end..];
    }
    out.push_str(rest);
    out
}

/// Resolve files referenced by `#[cfg(test)] mod <name>;` in `src_dir`.
fn collect_cfg_test_module_files(src_dir: &Path, files: &[PathBuf]) -> HashSet<PathBuf> {
    let mod_re = regex::Regex::new(
        r"(?m)#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z0-9_]+)\s*;",
    )
    .unwrap();
    let mut test_files = HashSet::new();
    for path in files {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name == "tests.rs" || file_name == "evaluation.rs" {
            test_files.insert(path.clone());
        }
        let src = fs::read_to_string(path).unwrap();
        let parent_dir = if file_name == "mod.rs" || file_name == "lib.rs" || file_name == "main.rs"
        {
            path.parent().unwrap().to_path_buf()
        } else {
            path.with_extension("")
        };
        for cap in mod_re.captures_iter(&src) {
            let name = &cap[1];
            let candidate_file = parent_dir.join(format!("{name}.rs"));
            let candidate_mod = parent_dir.join(name).join("mod.rs");
            if candidate_file.exists() {
                test_files.insert(candidate_file);
            }
            if candidate_mod.exists() {
                let subdir = parent_dir.join(name);
                for f in files {
                    if f.starts_with(&subdir) {
                        test_files.insert(f.clone());
                    }
                }
            }
        }
    }
    let _ = src_dir;
    test_files
}

fn strip_line_comment(line: &str) -> &str {
    // Simple strip for lines starting with `//` or trailing comments outside strings.
    let trimmed = line.trim_start();
    if trimmed.starts_with("//") {
        return "";
    }
    line
}

#[test]
fn no_db_or_http_in_src_unit_tests() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = rust_files(&src_dir);
    let whole_test_files = collect_cfg_test_module_files(&src_dir, &files);

    let forbidden = [
        ("#[sqlx::test", "#[sqlx::test]"),
        ("TcpListener::bind", "TcpListener::bind"),
        ("Router::new", "axum::Router::new / Router::new"),
    ];

    let mut violations = Vec::new();
    for path in &files {
        let src = fs::read_to_string(path).unwrap();
        let rel = path.strip_prefix(&src_dir).unwrap().display();
        let sections: Vec<(usize, &str)> = if whole_test_files.contains(path) {
            vec![(1, src.as_str())]
        } else {
            extract_cfg_test_blocks(&src)
        };
        for (base_line, section) in sections {
            for (offset, raw_line) in section.lines().enumerate() {
                let code = strip_line_comment(raw_line);
                for (needle, label) in forbidden {
                    if code.contains(needle) {
                        violations.push(format!(
                            "src/{rel}:{} uses forbidden `{label}` in unit test: {}",
                            base_line + offset,
                            raw_line.trim()
                        ));
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Unit tests under backend/src/ must remain pure & offline (move DB/HTTP tests to backend/tests/):\n{}",
        violations.join("\n")
    );
}

#[test]
fn no_secret_leak_in_debug_or_tracing() {
    // 1. Static check: credential-bearing structs in backend/src/ must not derive raw Debug.
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let struct_re = regex::Regex::new(
        r"(?s)((?:#\[[^\]]*\]\s*)+)(?:pub(?:\([^)]*\))?\s+)?struct\s+(\w+)\s*\{([^}]*)\}",
    )
    .unwrap();
    let derive_debug_re = regex::Regex::new(r"#\[derive\([^\]]*\bDebug\b").unwrap();
    let field_re = regex::Regex::new(r"(?m)^\s*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:").unwrap();

    let is_raw_credential_field = |field: &str| -> bool {
        let lower = field.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "must_change_password"
                | "can_change_password"
                | "session_must_change_password"
                | "password_hash"
        ) {
            return false;
        }
        lower.contains("password") || lower.contains("secret") || lower.contains("api_key")
    };

    let mut debug_violations = Vec::new();
    for path in rust_files(&src_dir) {
        if path.file_name().is_some_and(|n| n == "tests.rs") {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        let src = without_cfg_test_blocks(&raw);
        let rel = path.strip_prefix(&src_dir).unwrap().display();
        for cap in struct_re.captures_iter(&src) {
            let attrs = &cap[1];
            let struct_name = &cap[2];
            let body = &cap[3];
            if !derive_debug_re.is_match(attrs) {
                continue;
            }
            let secret_fields: Vec<&str> = field_re
                .captures_iter(body)
                .map(|c| c.get(1).unwrap().as_str())
                .filter(|f| is_raw_credential_field(f))
                .collect();
            if !secret_fields.is_empty() {
                debug_violations.push(format!(
                    "src/{rel}: struct `{struct_name}` derives Debug with credential fields {secret_fields:?}"
                ));
            }
        }
    }
    assert!(
        debug_violations.is_empty(),
        "Credential-bearing structs must implement redacted Debug instead of #[derive(Debug)]:\n{}",
        debug_violations.join("\n")
    );

    // 2. SmtpConfig Debug redaction (migrated from src/mail.rs).
    let smtp = SmtpConfig {
        host: "smtp.example.test".to_string(),
        port: 587,
        username: Some("mailer-user".to_string()),
        password: Some("p4ssw0rd-secret".to_string()),
        security: Security::StartTls,
        from: "Socrates <noreply@example.test>".to_string(),
        to: vec!["ops@example.test".to_string()],
    };
    let text = format!("{smtp:?}");
    for (i, secret) in [
        "mailer-user",
        "p4ssw0rd-secret",
        "ops@example.test",
        "noreply@example.test",
    ]
    .into_iter()
    .enumerate()
    {
        assert!(
            !text.contains(secret),
            "SmtpConfig Debug output leaked forbidden value #{i}"
        );
    }
    assert!(text.contains("smtp.example.test"));

    // 3. logging::env_filter drops genai events even when RUST_LOG=trace (migrated from src/observability/logging.rs).
    for (spec, app_visible) in [
        (None, true),
        (Some("trace"), true),
        (Some("debug,genai=debug"), true),
        (Some("trace,not valid[[="), true),
        (Some("genai=trace"), false),
        (Some("genai::adapter::gemini=trace"), false),
    ] {
        let (captured, _guard) = logs::capture(|writer| {
            logging::json_subscriber()
                .with_env_filter(logging::env_filter(spec))
                .with_writer(writer)
                .finish()
        });
        tracing::error!(target: "genai::adapter::gemini", "GENAI-LEAK-SENTINEL");
        tracing::error!(target: "socrates_chat_backend::chat::reply", "APP-EVENT-SENTINEL");
        let out = captured.text();
        assert_eq!(
            out.contains("APP-EVENT-SENTINEL"),
            app_visible,
            "app events: {spec:?}"
        );
        assert!(
            !out.contains("GENAI-LEAK-SENTINEL"),
            "genai logs leak: {spec:?}"
        );
    }
}

#[test]
fn provider_catalog_ssrf_guard() {
    // 1. Provider list is pinned and excludes unsafe/local/unsupported adapters.
    let ids: Vec<&str> = providers().iter().map(|p| p.id).collect();
    assert_eq!(
        ids,
        [
            "openai",
            "anthropic",
            "gemini",
            "groq",
            "deepseek",
            "xai",
            "mistral",
            "together",
            "fireworks",
            "openrouter",
            "nebius"
        ]
    );
    for excluded in [
        "ollama",
        "ollama_cloud",
        "omlx",
        "vertex",
        "bedrock",
        "github_copilot",
        "opencode_go",
        "openai_resp",
        "custom",
    ] {
        assert!(find(excluded).is_none(), "{excluded}");
    }
    assert_eq!(find("openai").unwrap().adapter, AdapterKind::OpenAI);
    let gateways: Vec<&str> = providers()
        .iter()
        .filter(|p| p.is_gateway())
        .map(|p| p.id)
        .collect();
    assert_eq!(gateways, ["openrouter"]);

    // 2. IDs match DB format and are unique.
    let mut seen = HashSet::new();
    for p in providers() {
        assert!(
            !p.id.is_empty()
                && p.id.len() <= 64
                && p.id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-'),
            "{}",
            p.id
        );
        assert!(seen.insert(p.id), "duplicate {}", p.id);
        assert!(!p.name.trim().is_empty());
    }

    // 3. Every endpoint is a public https host ending with `/`.
    for p in providers() {
        let url = reqwest::Url::parse(p.endpoint).unwrap_or_else(|_| panic!("{}", p.id));
        assert_eq!(url.scheme(), "https", "{}", p.id);
        assert!(p.endpoint.ends_with('/'), "{}", p.id);
        assert!(
            url.username().is_empty() && url.password().is_none(),
            "{}",
            p.id
        );
        assert!(url.port().is_none(), "{}", p.id);
        assert!(
            url.query().is_none() && url.fragment().is_none(),
            "{}",
            p.id
        );
        let host = url.host_str().unwrap();
        assert!(host.parse::<std::net::IpAddr>().is_err(), "{host}");
        assert!(host.contains('.'), "{host}");
        for bad in [
            "localhost",
            ".local",
            ".internal",
            ".lan",
            ".home",
            ".localdomain",
        ] {
            assert!(
                !host.ends_with(bad) && host != bad.trim_start_matches('.'),
                "{host}"
            );
        }
    }

    // 4. Lookup is exact and case-sensitive.
    assert_eq!(find("openai").unwrap().id, "openai");
    assert!(find("OpenAI").is_none());
    assert!(find("").is_none());
    assert!(find("openai ").is_none());
}

#[test]
fn route_policy_completeness() {
    let documented: Vec<String> = openapi::document().paths.paths.into_keys().collect();
    let documented_set: HashSet<&str> = documented.iter().map(String::as_str).collect();

    // 1. MAINTENANCE_EXEMPT FE/BE parity (migrated from src/pipeline/tests.rs).
    let contract_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../frontend/src/test/contract.ts"
    );
    let contract_src = fs::read_to_string(contract_path).expect("frontend contract.ts is readable");
    let literal = contract_src
        .lines()
        .find_map(|line| line.strip_prefix("const MAINTENANCE_EXEMPT = /"))
        .and_then(|rest| rest.strip_suffix('/'))
        .expect("contract.ts declares MAINTENANCE_EXEMPT as a regex literal");
    let frontend =
        regex::Regex::new(&literal.replace("\\/", "/")).expect("MAINTENANCE_EXEMPT regex compiles");
    for path in documented
        .iter()
        .map(String::as_str)
        .chain(["/api/docs", "/api/docs/index.html"])
    {
        assert_eq!(
            AppState::is_maintenance_exempt(path),
            frontend.is_match(path),
            "MAINTENANCE_EXEMPT FE/BE mismatch on {path}"
        );
    }

    // 2. LONG_RUNNING_ROUTES completeness against OpenAPI and matcher.
    let mut seen_long = HashSet::new();
    for route in LONG_RUNNING_ROUTES {
        assert!(
            seen_long.insert(route),
            "duplicate LONG_RUNNING_ROUTES: {route}"
        );
        assert!(
            documented_set.contains(route),
            "LONG_RUNNING_ROUTES contains undocumented route: {route}"
        );
        assert!(AppState::is_long_running_route(route), "{route}");
    }
    for route in &documented {
        assert_eq!(
            AppState::is_long_running_route(route),
            LONG_RUNNING_ROUTES.contains(&route.as_str()),
            "{route}"
        );
    }

    // 3. trace_spans ignored-route policy against OpenAPI.
    for route in ["/health", "/ready", "/api/admin/metrics"] {
        assert!(trace_spans::is_ignored_route(route), "{route}");
    }
    for route in ["/ready", "/api/admin/metrics"] {
        assert!(
            documented_set.contains(route),
            "ignored trace route missing from OpenAPI: {route}"
        );
    }
    for route in ["/api/conversations", "/api/me"] {
        assert!(!trace_spans::is_ignored_route(route), "{route}");
    }

    // 4. announcements TEXT_LIMIT / TRANSLATION_LIMIT constants state their own numeric limits.
    let ann_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/announcements.rs");
    let ann_src = fs::read_to_string(&ann_path).expect("announcements.rs is readable");
    let max_text: usize = regex::Regex::new(r"const MAX_TEXT_CHARS:\s*usize\s*=\s*(\d+);")
        .unwrap()
        .captures(&ann_src)
        .expect("MAX_TEXT_CHARS constant")[1]
        .parse()
        .unwrap();
    let max_translation_re = regex::Regex::new(
        r"const MAX_TRANSLATION_CHARS:\s*usize\s*=\s*MAX_TEXT_CHARS\s*\*\s*(\w+);",
    )
    .unwrap();
    let max_translation_rhs = &max_translation_re
        .captures(&ann_src)
        .expect("MAX_TRANSLATION_CHARS constant")[1];
    let max_translation_mult: usize = match max_translation_rhs {
        "TRANSLATION_FACTOR" => {
            let input_src =
                fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/input_text.rs"))
                    .expect("input_text.rs is readable");
            regex::Regex::new(r"pub const TRANSLATION_FACTOR:\s*usize\s*=\s*(\d+);")
                .unwrap()
                .captures(&input_src)
                .expect("TRANSLATION_FACTOR constant")[1]
                .parse()
                .unwrap()
        }
        digits => digits.parse().expect("numeric translation multiplier"),
    };
    let max_translation = max_text * max_translation_mult;
    assert_ne!(max_text, max_translation);

    let limit_re = regex::Regex::new(
        r#"(?s)const (TEXT_LIMIT|TRANSLATION_LIMIT): TextLimit = TextLimit \{\s*max_chars:\s*(\w+),\s*message:\s*"([^"]+)""#,
    )
    .unwrap();
    let mut found_limits = HashSet::new();
    for cap in limit_re.captures_iter(&ann_src) {
        let name = &cap[1];
        let max_ident = &cap[2];
        let msg = &cap[3];
        let expected_chars = match max_ident {
            "MAX_TEXT_CHARS" => max_text,
            "MAX_TRANSLATION_CHARS" => max_translation,
            other => panic!("unexpected max_chars identifier for {name}: {other}"),
        };
        assert!(
            msg.contains(&expected_chars.to_string()),
            "{name} message `{msg}` does not state its own limit {expected_chars}"
        );
        found_limits.insert(name.to_owned());
    }
    assert!(found_limits.contains("TEXT_LIMIT"));
    assert!(found_limits.contains("TRANSLATION_LIMIT"));
}

/// 包裝後的 future 不能把內層 future 內嵌進自己：未最佳化的建置裡，內嵌會讓大型背景工作
/// 在 `tokio::spawn` 之前先吃掉呼叫端的堆疊。
#[test]
fn telemetry_future_size_guard() {
    let large = async move {
        let buffer = [0u8; 65536];
        tokio::task::yield_now().await;
        std::hint::black_box(buffer.len())
    };
    assert!(std::mem::size_of_val(&large) >= 65536);
    let wrapped = diagnostics::inherit_request(telemetry::in_component_span(
        "background_job",
        "large",
        large,
    ));
    assert!(
        std::mem::size_of_val(&wrapped) < 4096,
        "wrapped future size: {}",
        std::mem::size_of_val(&wrapped)
    );
}
