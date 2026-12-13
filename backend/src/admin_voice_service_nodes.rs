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
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState, accounts,
    admin_voice_nodes::is_internal_host,
    auth::RequireAdmin,
    error::{ApiError, ErrorBody},
    voice_nodes::{ENV_NODE, NodeId, NodeStatus},
    voice_service_nodes::{ENV_ASR, ENV_SESSION, ENV_TTS, Kind, ServiceNode},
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
}

pub(crate) fn view(state: &AppState, node: &ServiceNode) -> ServiceNodeView {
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
    }
}

type Row = (Uuid, String, String, String, String);

fn node_of(row: Row) -> Option<ServiceNode> {
    let (id, name, kind, url, status) = row;
    Some(ServiceNode {
        id: NodeId::Db(id),
        kind: Kind::parse(&kind)?,
        name,
        url,
        status: NodeStatus::parse(&status)?,
    })
}

/// SQL 要是字面字串，欄位清單用巨集展開。
macro_rules! columns {
    () => {
        "id, name, kind, url, status"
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
    let mut nodes: Vec<ServiceNode> = state
        .voice_service_nodes
        .all(&state.pool)
        .await
        .into_iter()
        .filter(|n| n.id == NodeId::Env)
        .collect();
    nodes.extend(rows.into_iter().filter_map(node_of));
    let items: Vec<_> = nodes.iter().map(|n| view(&state, n)).collect();
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(items)))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct NewServiceNode {
    name: String,
    /// `asr`、`tts` 或 `session`（獨立語音節點，S-21）
    kind: String,
    /// `asr`／`tts`：OpenAI 相容的 base URL（含 `/v1`）；`session`：節點的 `http://host:port`（不含路徑）。
    /// `http://` 或 `https://`，主機必須是內網
    url: String,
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
    Ok(url.to_string())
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
async fn audit(
    conn: &mut PgConnection,
    actor: Uuid,
    action: &str,
    id: Uuid,
    name: &str,
) -> Result<(), sqlx::Error> {
    accounts::audit(conn, actor, action, &format!("{id} {name}"), None).await
}

#[utoipa::path(
    post,
    path = "/api/admin/voice-service-nodes",
    tag = "admin",
    summary = "新增語音服務節點",
    request_body = NewServiceNode,
    responses(
        (status = 201, body = ServiceNodeView),
        (status = 400, description = "invalid_name／invalid_kind／invalid_service_url／service_url_not_internal／invalid_request", body = ErrorBody),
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
    let mut tx = state.pool.begin().await?;
    let row: Row = sqlx::query_as(concat!(
        "INSERT INTO voice_service_nodes (name, kind, url) VALUES ($1, $2, $3) RETURNING ",
        columns!()
    ))
    .bind(&name)
    .bind(kind.as_str())
    .bind(&url)
    .fetch_one(&mut *tx)
    .await
    .map_err(name_taken)?;
    audit(
        &mut tx,
        cu.user.id,
        "voice_service_node_create",
        row.0,
        &name,
    )
    .await?;
    tx.commit().await?;
    state.voice_service_nodes.invalidate();
    let node = node_of(row).ok_or_else(ApiError::not_found)?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "no-store")],
        Json(view(&state, &node)),
    ))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ServiceNodePatch {
    name: Option<String>,
    url: Option<String>,
    /// `active`／`draining`／`disabled`
    status: Option<String>,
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
        (status = 400, description = "invalid_name／invalid_service_url／service_url_not_internal／invalid_status／invalid_request", body = ErrorBody),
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
    let row: Option<Row> = sqlx::query_as(concat!(
        "UPDATE voice_service_nodes SET
             name = COALESCE($2, name),
             url = COALESCE($3, url),
             status = COALESCE($4, status),
             updated_at = now()
         WHERE id = $1 RETURNING ",
        columns!()
    ))
    .bind(id)
    .bind(name)
    .bind(url.as_deref())
    .bind(status)
    .fetch_optional(&mut *tx)
    .await
    .map_err(name_taken)?;
    let row = row.ok_or_else(ApiError::not_found)?;
    audit(&mut tx, cu.user.id, "voice_service_node_update", id, &row.1).await?;
    tx.commit().await?;
    let node = node_of(row).ok_or_else(ApiError::not_found)?;
    if url.is_some() {
        state.voice_service_nodes.forget(node.key());
    }
    state.voice_service_nodes.invalidate();
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(view(&state, &node)),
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
    audit(&mut tx, cu.user.id, "voice_service_node_delete", id, &name).await?;
    tx.commit().await?;
    if let Some(kind) = Kind::parse(&kind) {
        state.voice_service_nodes.forget((kind, NodeId::Db(id)));
    }
    state.voice_service_nodes.invalidate();
    Ok(StatusCode::NO_CONTENT)
}
