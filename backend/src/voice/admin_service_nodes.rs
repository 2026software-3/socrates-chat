//! 語音服務節點（S-19.1）的管理 API：管理者在管理頁新增、編輯、暫停、移除 ASR／TTS 服務。

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    voice::admin_nodes::is_internal_host,
    voice::nodes::{ENV_NODE, NodeId, NodeStatus},
    voice::service_nodes::{ENV_ASR, ENV_SESSION, ENV_TTS, Kind, ServiceNode, session_url_is_safe},
};

const MAX_NAME_CHARS: usize = 100;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/voice-service-nodes", get(list).post(create))
        .route(
            "/api/admin/voice-service-nodes/{id}",
            axum::routing::patch(update).delete(remove),
        )
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ServiceNodeView {
    /// 環境節點是 `env-asr`／`env-tts`；其他是節點的 UUID
    pub(crate) id: String,
    pub(crate) name: String,
    /// `asr`／`tts`／`session`
    pub(crate) kind: String,
    pub(crate) url: String,
    /// `active`／`draining`／`disabled`
    pub(crate) status: String,
    /// 最近的探測結果
    pub(crate) healthy: bool,
    /// 目前進行中的請求數（這個程序的記憶體，重啟歸零）
    pub(crate) in_flight: usize,
    /// 環境節點由環境變數決定，不能改也不能刪
    pub(crate) read_only: bool,
    /// 是否已設定節點密鑰（只回報有沒有，不回報內容）
    pub(crate) token_set: bool,
}

pub(crate) fn view(state: &AppState, node: &ServiceNode, token_set: bool) -> ServiceNodeView {
    let (id, read_only) = match node.id {
        NodeId::Env => (node.name.clone(), true),
        NodeId::Db(id) => (id.to_string(), false),
    };
    ServiceNodeView {
        id,
        name: node.name.clone(),
        kind: node.kind.as_str().into(),
        url: node.url.clone(),
        status: node.status.as_str().into(),
        healthy: state.voice_service_nodes.is_healthy(node.key()),
        in_flight: state.voice_service_nodes.in_flight(node.key()),
        read_only,
        token_set,
    }
}

/// 列 = (id, 名稱, 種類, 網址, 狀態, 是否有密鑰)。
type Row = (Uuid, String, String, String, String, bool);

fn node_of(row: Row) -> Option<(ServiceNode, bool)> {
    let (id, name, kind, url, status, token_set) = row;
    let node = ServiceNode {
        id: NodeId::Db(id),
        kind: Kind::parse(&kind)?,
        name,
        url,
        status: NodeStatus::parse(&status)?,
        token: None,
    };
    Some((node, token_set))
}

/// SQL 要是字面字串，欄位清單用巨集展開。密文本身不會被選出，只選「有沒有」。
macro_rules! columns {
    () => {
        "id, name, kind, url, status, (token_ciphertext IS NOT NULL)"
    };
}

#[utoipa::path(
    get,
    path = "/api/admin/voice-service-nodes",
    tag = "admin",
    summary = "列出語音服務節點（含環境節點）",
    responses(
        (status = 200, body = [ServiceNodeView]),
        (status = 401, description = "未登入", body = ErrorBody),
        (status = 403, description = "不是管理者", body = ErrorBody)
    )
)]
pub(crate) async fn list(
    RequireAdmin(_): RequireAdmin,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM voice_service_nodes ORDER BY kind, name"
    ))
    .fetch_all(&state.pool)
    .await?;
    let mut items: Vec<ServiceNodeView> = state
        .voice_service_nodes
        .all(&state.pool)
        .await
        .into_iter()
        .filter(|n| n.id == NodeId::Env)
        .map(|n| view(&state, &n, n.token.is_some()))
        .collect();
    items.extend(
        rows.into_iter()
            .filter_map(node_of)
            .map(|(node, token_set)| view(&state, &node, token_set)),
    );
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(items)))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewServiceNode {
    name: String,
    /// `asr`、`tts` 或 `session`（獨立語音節點，S-21）
    kind: String,
    /// `asr`／`tts`：OpenAI 相容的 base URL（含 `/v1`），`http://` 或 `https://`；
    /// `session`：節點的 `http(s)://host:port`（不含路徑），`http://` 只限本機與 tailnet 位址（`VOICE_NODE_ALLOW_INSECURE_HTTP=1` 時不限）。主機必須是內網
    url: String,
    /// 只能用於 `session`：節點要求的 bearer 密鑰。保存時加密，回應不會顯示內容；空白或不傳就是沒有密鑰。
    #[serde(default)]
    token: Option<String>,
}

const MAX_TOKEN_CHARS: usize = 512;

fn clean_token(raw: &str) -> Result<String, ApiError> {
    let token = raw.trim();
    if token.chars().count() > MAX_TOKEN_CHARS || token.chars().any(char::is_control) {
        return Err(ApiError::bad_request("invalid_token", "節點密鑰格式不符"));
    }
    Ok(token.to_string())
}

fn token_not_for_kind() -> ApiError {
    ApiError::bad_request("token_not_for_kind", "只有 session 種類的節點能設定密鑰")
}

/// 以教師 key 的加密金鑰加密密鑰；沒有加密金鑰時不保存（不退回明文）。
fn seal_token(
    state: &AppState,
    token: &str,
) -> Result<crate::teacher_keys::crypto::Sealed, ApiError> {
    let cipher = state
        .config
        .teacher_key_cipher
        .as_deref()
        .ok_or(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "token_encryption_unavailable",
            "尚未設定加密金鑰，暫時無法保存節點密鑰",
        ))?;
    Ok(cipher.encrypt(token))
}

fn invalid_body(_: JsonRejection) -> ApiError {
    ApiError::bad_request("invalid_request", "請求內容不正確")
}

fn clean_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
        || [ENV_NODE, ENV_ASR, ENV_TTS, ENV_SESSION].contains(&name)
    {
        return Err(ApiError::bad_request("invalid_name", "節點名稱不符"));
    }
    Ok(name.to_string())
}

fn clean_kind(raw: &str) -> Result<Kind, ApiError> {
    Kind::parse(raw).ok_or(ApiError::bad_request(
        "invalid_kind",
        "種類必須是 asr、tts 或 session",
    ))
}

/// 回傳解析後的寫法（scheme 與主機小寫、一定有 `//`），存進資料庫的就是檢查過的網址。
fn clean_url(raw: &str) -> Result<String, ApiError> {
    let url = raw.trim();
    let parsed = Url::parse(url)
        .ok()
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
        .filter(|u| u.username().is_empty() && u.password().is_none())
        .filter(|_| !url.chars().any(char::is_control))
        .ok_or_else(|| {
            ApiError::bad_request(
                "invalid_service_url",
                "網址必須是 http:// 或 https://，且不能帶帳號密碼",
            )
        })?;
    if !parsed.host_str().is_some_and(is_internal_host) {
        return Err(ApiError::bad_request(
            "service_url_not_internal",
            "節點網址必須是內網位址或內部主機名稱",
        ));
    }
    Ok(parsed.into())
}

/// 語音節點（session）的明文 `http://` 只限本機與 tailnet 位址。
fn check_session_url(state: &AppState, url: &str) -> Result<(), ApiError> {
    let insecure_http = state.voice_service_nodes.insecure_node_http();
    if Url::parse(url).is_ok_and(|u| session_url_is_safe(&u, insecure_http)) {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "session_url_requires_https",
            "http:// 只能用於本機或 tailnet 位址，其他位址請用 https://",
        ))
    }
}

/// 兩個網址是否指向同一個通訊協定、主機與埠。
fn same_origin(a: &str, b: &str) -> bool {
    matches!((Url::parse(a), Url::parse(b)), (Ok(a), Ok(b)) if a.origin() == b.origin())
}

fn name_taken(e: sqlx::Error) -> ApiError {
    if e.as_database_error()
        .is_some_and(|d| d.is_unique_violation())
    {
        ApiError::conflict("voice_service_node_name_taken", "節點名稱已被使用")
    } else {
        e.into()
    }
}

/// 稽核的對象：節點 `id` 與名稱（不含網址）。
fn audit_target(id: Uuid, name: &str) -> String {
    format!("{id} {name}")
}

#[utoipa::path(
    post,
    path = "/api/admin/voice-service-nodes",
    tag = "admin",
    summary = "新增語音服務節點",
    request_body = NewServiceNode,
    responses(
        (status = 201, body = ServiceNodeView),
        (status = 400, description = "invalid_name／invalid_kind／invalid_service_url／service_url_not_internal／session_url_requires_https／invalid_request", body = ErrorBody),
        (status = 401, description = "未登入", body = ErrorBody),
        (status = 403, description = "不是管理者", body = ErrorBody),
        (status = 409, description = "voice_service_node_name_taken", body = ErrorBody)
    )
)]
pub(crate) async fn create(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    body: Result<Json<NewServiceNode>, JsonRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Json(body) = body.map_err(invalid_body)?;
    let name = clean_name(&body.name)?;
    let kind = clean_kind(&body.kind)?;
    let url = clean_url(&body.url)?;
    let token = match body.token.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => Some(clean_token(raw)?),
    };
    if token.is_some() && kind != Kind::Session {
        return Err(token_not_for_kind());
    }
    if kind == Kind::Session {
        check_session_url(&state, &url)?;
    }
    let sealed = token
        .as_deref()
        .map(|t| seal_token(&state, t))
        .transpose()?;
    let mut tx = state.pool.begin().await?;
    let row: Row = sqlx::query_as(concat!(
        "INSERT INTO voice_service_nodes (name, kind, url, token_key_id, token_ciphertext)
         VALUES ($1, $2, $3, $4, $5) RETURNING ",
        columns!()
    ))
    .bind(&name)
    .bind(kind.as_str())
    .bind(&url)
    .bind(sealed.as_ref().map(|s| s.key_id.as_str()))
    .bind(sealed.as_ref().map(|s| s.ciphertext.as_slice()))
    .fetch_one(&mut *tx)
    .await
    .map_err(name_taken)?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::VoiceServiceNodeCreate,
            &audit_target(row.0, &name),
        ),
    )
    .await?;
    tx.commit().await?;
    state.voice_service_nodes.invalidate();
    let (node, token_set) = node_of(row).ok_or_else(ApiError::not_found)?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(view(&state, &node, token_set)),
    ))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ServiceNodePatch {
    name: Option<String>,
    url: Option<String>,
    /// `active`／`draining`／`disabled`
    status: Option<String>,
    /// 只能用於 `session` 種類：新的密鑰；空白表示清除；不傳就不動，
    /// 但 `url` 的通訊協定、主機或埠改變時會清除
    token: Option<String>,
}

#[utoipa::path(
    patch,
    path = "/api/admin/voice-service-nodes/{id}",
    tag = "admin",
    summary = "修改語音服務節點的名稱、網址或狀態（種類不能改）",
    params(("id" = Uuid, Path)),
    request_body = ServiceNodePatch,
    responses(
        (status = 200, body = ServiceNodeView),
        (status = 400, description = "invalid_name／invalid_service_url／service_url_not_internal／session_url_requires_https／invalid_status／invalid_request", body = ErrorBody),
        (status = 401, description = "未登入", body = ErrorBody),
        (status = 403, description = "不是管理者", body = ErrorBody),
        (status = 404, description = "節點不存在", body = ErrorBody),
        (status = 409, description = "voice_service_node_name_taken", body = ErrorBody)
    )
)]
pub(crate) async fn update(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    body: Result<Json<ServiceNodePatch>, JsonRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let Json(body) = body.map_err(invalid_body)?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let url = body.url.as_deref().map(clean_url).transpose()?;
    // None：不動；Some(None)：清除；Some(Some(t))：設定新密鑰
    let token: Option<Option<String>> = match body.token.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(raw) => Some(Some(clean_token(raw)?)),
    };
    let mut sealed = match &token {
        Some(Some(t)) => Some(Some(seal_token(&state, t)?)),
        Some(None) => Some(None),
        None => None,
    };
    let status = body
        .status
        .as_deref()
        .map(|s| {
            NodeStatus::parse(s)
                .ok_or(ApiError::bad_request("invalid_status", "狀態不符"))
                .map(NodeStatus::as_str)
        })
        .transpose()?;
    let mut tx = state.pool.begin().await?;
    if token.is_some() || url.is_some() {
        let current: Option<(String, String)> =
            sqlx::query_as("SELECT kind, url FROM voice_service_nodes WHERE id = $1 FOR UPDATE")
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        let (kind, old_url) = current.ok_or_else(ApiError::not_found)?;
        let is_session = kind == Kind::Session.as_str();
        // 密鑰只屬於 session 種類；先檢查，避免靠資料庫的 CHECK 失敗（那會變成 500）
        if token.is_some() && !is_session {
            return Err(token_not_for_kind());
        }
        if let Some(new_url) = url.as_deref().filter(|_| is_session) {
            check_session_url(&state, new_url)?;
            // 換了位址又沒給新密鑰：清除舊密鑰，不把它送到別台主機
            if token.is_none() && !same_origin(&old_url, new_url) {
                sealed = Some(None);
            }
        }
    }
    let (token_provided, key_id, ciphertext) = match sealed {
        Some(Some(s)) => (true, Some(s.key_id), Some(s.ciphertext)),
        Some(None) => (true, None, None),
        None => (false, None, None),
    };
    let row: Option<Row> = sqlx::query_as(concat!(
        "UPDATE voice_service_nodes SET
             name = COALESCE($2, name),
             url = COALESCE($3, url),
             status = COALESCE($4, status),
             token_key_id = CASE WHEN $5 THEN $6 ELSE token_key_id END,
             token_ciphertext = CASE WHEN $5 THEN $7 ELSE token_ciphertext END,
             updated_at = now()
         WHERE id = $1 RETURNING ",
        columns!()
    ))
    .bind(id)
    .bind(name)
    .bind(url.as_deref())
    .bind(status)
    .bind(token_provided)
    .bind(key_id)
    .bind(ciphertext)
    .fetch_optional(&mut *tx)
    .await
    .map_err(name_taken)?;
    let row = row.ok_or_else(ApiError::not_found)?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::VoiceServiceNodeUpdate,
            &audit_target(id, &row.1),
        ),
    )
    .await?;
    tx.commit().await?;
    let (node, token_set) = node_of(row).ok_or_else(ApiError::not_found)?;
    // 網址或密鑰改了：忘掉舊的連線狀態（例如因密鑰被拒而標記的不健康）
    if url.is_some() || token_provided {
        state.voice_service_nodes.forget(node.key());
    }
    state.voice_service_nodes.invalidate();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(view(&state, &node, token_set)),
    ))
}

#[utoipa::path(
    delete,
    path = "/api/admin/voice-service-nodes/{id}",
    tag = "admin",
    summary = "移除語音服務節點；進行中的請求照常完成，之後不再選到它",
    params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "已移除"),
        (status = 401, description = "未登入", body = ErrorBody),
        (status = 403, description = "不是管理者", body = ErrorBody),
        (status = 404, description = "節點不存在", body = ErrorBody)
    )
)]
pub(crate) async fn remove(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.pool.begin().await?;
    let row: Option<(String, String)> =
        sqlx::query_as("DELETE FROM voice_service_nodes WHERE id = $1 RETURNING name, kind")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let (name, kind) = row.ok_or_else(ApiError::not_found)?;
    audit::record(
        &mut tx,
        AuditEntry::new(
            cu.user.id,
            AuditAction::VoiceServiceNodeDelete,
            &audit_target(id, &name),
        ),
    )
    .await?;
    tx.commit().await?;
    if let Some(kind) = Kind::parse(&kind) {
        state.voice_service_nodes.forget((kind, NodeId::Db(id)));
    }
    state.voice_service_nodes.invalidate();
    Ok(StatusCode::NO_CONTENT)
}
