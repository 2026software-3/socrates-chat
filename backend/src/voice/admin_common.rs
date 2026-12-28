//! 語音節點與語音服務節點管理 API 共用的欄位驗證、錯誤對應與稽核格式。

use std::net::IpAddr;

use reqwest::Url;
use uuid::Uuid;

use crate::{
    error::{ApiError, is_unique_violation},
    voice::nodes::NodeStatus,
};

pub(crate) const MAX_NAME_CHARS: usize = 100;

/// 內部主機名稱的後綴：容器／區網常用的名稱，加上 tailnet 的 MagicDNS（`.ts.net`，解析結果是 tailnet 位址）。
const INTERNAL_SUFFIXES: [&str; 5] = [".internal", ".local", ".lan", ".localdomain", ".ts.net"];

/// 只判斷寫法，不做 DNS 解析：IP 必須是私有、迴路、link-local、CGNAT（tailnet）；
/// 主機名稱必須沒有點（例如 compose 服務名 `cascade`）或以內部後綴結尾。
pub(crate) fn is_internal_host(host: &str) -> bool {
    // `Url` 已把 134744072、0x7f.1 這類寫法正規化成點分十進位；IPv6 帶方括號
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    match bare.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || (a == 100 && (64..=127).contains(&b))
        }
        Ok(IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
        Err(_) => {
            let name = host.trim_end_matches('.').to_ascii_lowercase();
            !name.is_empty()
                && (!name.contains('.')
                    || INTERNAL_SUFFIXES
                        .iter()
                        .any(|suffix| name.ends_with(suffix)))
        }
    }
}

pub(crate) fn clean_name(raw: &str, reserved: &[&str]) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
        || reserved.contains(&name)
    {
        return Err(ApiError::bad_request("invalid_name", "節點名稱不符"));
    }
    Ok(name.to_string())
}

/// 回傳解析後的寫法（scheme 與主機小寫、一定有 `//`），存進資料庫的就是檢查過的網址。
pub(crate) fn clean_internal_url(
    raw: &str,
    schemes: &[&str],
    reject_credentials: bool,
    invalid_code: &'static str,
    invalid_msg: &'static str,
    non_internal_code: &'static str,
) -> Result<String, ApiError> {
    let url = raw.trim();
    let parsed = Url::parse(url)
        .ok()
        .filter(|u| schemes.contains(&u.scheme()) && u.has_host())
        .filter(|u| !reject_credentials || (u.username().is_empty() && u.password().is_none()))
        .filter(|_| !url.chars().any(char::is_control))
        .ok_or_else(|| ApiError::bad_request(invalid_code, invalid_msg))?;
    if !parsed.host_str().is_some_and(is_internal_host) {
        return Err(ApiError::bad_request(
            non_internal_code,
            "節點網址必須是內網位址或內部主機名稱",
        ));
    }
    Ok(parsed.into())
}

pub(crate) fn clean_status(raw: &str) -> Result<&'static str, ApiError> {
    NodeStatus::parse(raw)
        .ok_or(ApiError::bad_request("invalid_status", "狀態不符"))
        .map(NodeStatus::as_str)
}

pub(crate) fn name_taken(e: sqlx::Error, code: &'static str) -> ApiError {
    if is_unique_violation(&e, None) {
        ApiError::conflict(code, "節點名稱已被使用")
    } else {
        e.into()
    }
}

/// 稽核的對象：節點 `id` 與名稱（不含網址與密鑰）。
pub(crate) fn audit_target(id: Uuid, name: &str) -> String {
    format!("{id} {name}")
}
