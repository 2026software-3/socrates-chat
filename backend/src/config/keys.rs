use std::{
    env, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::ai::key_pool::{merge_keys, parse_key_lines};

use super::ConfigError;

const DEFAULT_KEY_FILES: [&str; 2] = [".apikeylist", "../.apikeylist"];

pub fn teacher_key_cipher_from_env()
-> Result<Option<Arc<crate::teacher_keys::crypto::KeyCipher>>, ConfigError> {
    match env::var("TEACHER_KEY_ENCRYPTION_KEYS") {
        Ok(v) if !v.trim().is_empty() => crate::teacher_keys::crypto::KeyCipher::parse(&v)
            .map(|c| Some(Arc::new(c)))
            .map_err(|e| ConfigError(e.to_string())),
        _ => Ok(None),
    }
}

/// 解析 Google API 金鑰：優先使用該服務專用變數，未設定或留白時改用共用的 `GOOGLE_API_KEY`。
pub fn resolve_google_api_key(specific: Option<&str>, shared: Option<&str>) -> Option<String> {
    [specific, shared]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|key| !key.is_empty())
        .map(str::to_owned)
}

/// 讀取所有 API key：`OPENAI_API_KEYS`（逗號分隔）加上金鑰清單檔（一行一把），合併去重。
/// 清單檔由 `OPENAI_API_KEYS_FILE` 指定（指定了就必須讀得到），否則找預設位置，找不到也沒關係。
pub fn load_openai_keys() -> Result<Vec<String>, ConfigError> {
    let explicit = env::var("OPENAI_API_KEYS_FILE")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let candidates: Vec<PathBuf> = match &explicit {
        Some(p) => vec![p.clone()],
        None => DEFAULT_KEY_FILES.iter().map(PathBuf::from).collect(),
    };
    gather_keys(
        &env::var("OPENAI_API_KEYS").unwrap_or_default(),
        &candidates,
        explicit.is_some(),
    )
}

/// 已淘汰的主機 key 設定：應用程式不再讀取，設了也只會被忽略；啟動時列出來，免得以為還有效。
/// `is_set` 回報該環境變數是否設了非空值。
pub fn retired_key_variables(is_set: impl Fn(&str) -> bool) -> Vec<&'static str> {
    ["OPENAI_API_KEY", "OPENAI_API_KEYS", "OPENAI_API_KEYS_FILE"]
        .into_iter()
        .filter(|name| is_set(name))
        .collect()
}

/// 已淘汰的環境變數系統 AI 模型設定：改由管理介面「系統 AI」管理，伺服器啟動不再讀取。
pub fn retired_host_ai_variables(is_set: impl Fn(&str) -> bool) -> Vec<&'static str> {
    [
        "OPENAI_MODEL",
        "OPENAI_FALLBACK_MODELS",
        "OPENAI_REASONING_EFFORT",
    ]
    .into_iter()
    .filter(|name| is_set(name))
    .collect()
}

#[doc(hidden)]
pub fn gather_keys(
    env_list: &str,
    candidates: &[PathBuf],
    file_required: bool,
) -> Result<Vec<String>, ConfigError> {
    let from_env: Vec<String> = env_list
        .split(',')
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .collect();
    let from_file = read_first_key_file(candidates, file_required)?;
    Ok(merge_keys(vec![from_env, from_file]))
}

fn read_first_key_file(candidates: &[PathBuf], required: bool) -> Result<Vec<String>, ConfigError> {
    for path in candidates {
        match fs::read_to_string(path) {
            Ok(raw) => return Ok(parse_key_lines(&raw)),
            Err(e) if e.kind() == io::ErrorKind::NotFound && !required => {}
            Err(e) => {
                // Docker secret 是 bind mount，沿用主機檔案的權限；容器內是非 root 使用者，
                // 檔案是 0600 就讀不到，所以把可能的原因講明
                return Err(ConfigError(format!(
                    "cannot read the API key file {} ({}); inside Docker the file must be \
                     readable by the container user, e.g. chmod 644",
                    Path::new(path).display(),
                    e.kind()
                )));
            }
        }
    }
    Ok(Vec::new())
}
