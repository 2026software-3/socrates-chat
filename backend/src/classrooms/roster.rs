use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::{
    AppState,
    audit::{self, AuditAction, AuditEntry},
    auth::password,
    auth::{RequireAdmin, RequireTeacher, hash_blocking},
    classrooms::roster_store::{self, Enrollment},
    classrooms::visible_classroom,
    error::ApiError,
    input_text::{Lines, MAX_PERSON_NAME_CHARS, clean},
    pagination::{self, Page, Pagination},
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/admin/teachers", get(list_teachers).post(add_teacher))
        .route("/api/admin/teachers/{email}", delete(remove_teacher))
        .route("/api/admin/admins", get(list_admins).post(add_admin))
        .route("/api/classrooms/{id}/roster", get(list_roster))
        .route("/api/classrooms/{id}/roster/import", post(import_roster))
        .route(
            "/api/classrooms/{id}/roster/{email}",
            delete(remove_from_roster),
        )
}

/// 電子郵件地址的實際上限（RFC 5321 的路徑 256 位元組，扣掉角括號）。
const MAX_EMAIL_CHARS: usize = 254;
/// 一次匯入的學生數：每位新學生都要雜湊一次密碼，整批在同一個交易裡完成。
const MAX_IMPORT_STUDENTS: usize = 500;
/// 回應只列出前幾筆錯誤；總數仍在 `errors`。
const MAX_REPORTED_ERRORS: usize = 20;

/// 去空白並轉小寫；格式不合回傳 `None`。只做基本檢查，真正的驗證由 Google 登入完成。
pub fn normalize_email(raw: &str) -> Option<String> {
    let e = raw.trim().trim_matches('"').trim().to_lowercase();
    let (local, domain) = e.split_once('@')?;
    let ok = e.chars().count() <= MAX_EMAIL_CHARS
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains('@')
        && !e.chars().any(char::is_whitespace);
    ok.then_some(e)
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct EmailBody {
    #[schema(max_length = 254)]
    email: String,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct EmailList {
    emails: Vec<String>,
}

const LIST_TEACHERS: &str = "SELECT email FROM teachers ORDER BY email";
const DELETE_TEACHER: &str = "DELETE FROM teachers WHERE email = lower($1)";

async fn list_emails(pool: &PgPool, sql: &'static str) -> Result<Vec<String>, ApiError> {
    let rows: Vec<(String,)> = sqlx::query_as(sql).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(e,)| e).collect())
}

#[utoipa::path(
    get,
    path = "/api/admin/teachers",
    tag = "admin",
    summary = "列出教師",
    responses((status = 200, description = "教師信箱", body = EmailList))
)]
pub(crate) async fn list_teachers(
    _: RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<EmailList>, ApiError> {
    Ok(Json(EmailList {
        emails: list_emails(&state.pool, LIST_TEACHERS).await?,
    }))
}

#[utoipa::path(
    post,
    path = "/api/admin/teachers",
    tag = "admin",
    summary = "新增教師（重複新增也回 204）",
    request_body = EmailBody,
    responses((status = 204, description = "完成"), (status = 400, description = "invalid_email", body = crate::error::ErrorBody))
)]
pub(crate) async fn add_teacher(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<EmailBody>,
) -> Result<StatusCode, ApiError> {
    let email = normalize_email(&body.email).ok_or(ApiError::invalid_email())?;
    let mut tx = state.pool.begin().await?;
    let r = sqlx::query("INSERT INTO teachers (email) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(&email)
        .execute(&mut *tx)
        .await?;
    if r.rows_affected() > 0 {
        audit::record(
            &mut tx,
            AuditEntry::new(cu.user.id, AuditAction::TeacherAdded, &email),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete,
    path = "/api/admin/teachers/{email}",
    tag = "admin",
    summary = "移除教師身分",
    params(("email" = String, Path, description = "電子郵件")),
    responses((status = 204, description = "已移除"), (status = 404, description = "not_found", body = crate::error::ErrorBody))
)]
pub(crate) async fn remove_teacher(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Path(email): Path<String>,
) -> Result<StatusCode, ApiError> {
    delete_email(
        &state.pool,
        DELETE_TEACHER,
        &email,
        cu.user.id,
        AuditAction::TeacherRemoved,
    )
    .await
}

async fn delete_email(
    pool: &PgPool,
    sql: &'static str,
    email: &str,
    actor: uuid::Uuid,
    action: AuditAction,
) -> Result<StatusCode, ApiError> {
    let mut tx = pool.begin().await?;
    let r = sqlx::query(sql).bind(email).execute(&mut *tx).await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    audit::record(
        &mut tx,
        AuditEntry::new(actor, action, &email.to_lowercase()),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

const LIST_ADMINS: &str =
    "SELECT email FROM users WHERE is_admin AND email IS NOT NULL ORDER BY email";

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AdminList {
    emails: Vec<String>,
    /// 環境變數 `ADMIN_EMAILS` 的第一個管理者信箱（小寫）；只有本人能重設其密碼。未設定時為 `null`。
    primary_email: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/admin/admins",
    tag = "admin",
    summary = "列出管理者",
    responses((status = 200, description = "管理者信箱與主要管理者信箱", body = AdminList), crate::error::CommonErrors)
)]
pub(crate) async fn list_admins(
    _: RequireAdmin,
    State(state): State<AppState>,
) -> Result<Json<AdminList>, ApiError> {
    Ok(Json(AdminList {
        emails: list_emails(&state.pool, LIST_ADMINS).await?,
        primary_email: state.config.primary_admin_email().map(str::to_lowercase),
    }))
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct AddAdminResponse {
    /// 正規化後的信箱。
    email: String,
    /// 只在新建帳號時出現，且只出現這一次；既有帳號升為管理者不動密碼，為 `null`。
    temporary_password: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ExistingUser {
    id: uuid::Uuid,
    is_admin: bool,
    is_student: bool,
}

#[utoipa::path(
    post,
    path = "/api/admin/admins",
    tag = "admin",
    summary = "新增管理者（沒有帳號就建立並產生臨時密碼；已是管理者則不做事）",
    request_body = EmailBody,
    responses(
        (status = 200, description = "完成；新建帳號時回臨時密碼", body = AddAdminResponse),
        (status = 400, description = "invalid_email", body = crate::error::ErrorBody),
        (status = 409, description = "is_student（學生帳號不能升為管理者）", body = crate::error::ErrorBody),
        crate::error::CommonErrors
    )
)]
pub(crate) async fn add_admin(
    RequireAdmin(cu): RequireAdmin,
    State(state): State<AppState>,
    Json(body): Json<EmailBody>,
) -> Result<Json<AddAdminResponse>, ApiError> {
    let email = normalize_email(&body.email).ok_or(ApiError::invalid_email())?;
    let temporary_password = password::generate_temporary();
    let hash = hash_blocking(temporary_password.clone()).await?;
    let mut tx = state.pool.begin().await?;
    let existing: Option<ExistingUser> = sqlx::query_as(
        "SELECT id, is_admin, student_id IS NOT NULL AS is_student FROM users WHERE email = $1 FOR NO KEY UPDATE",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let issued = match existing {
        Some(ExistingUser {
            is_student: true, ..
        }) => {
            return Err(ApiError::conflict("is_student", "學生帳號不能設為管理者"));
        }
        Some(ExistingUser { is_admin: true, .. }) => None,
        Some(ExistingUser { id, .. }) => {
            sqlx::query("UPDATE users SET is_admin = true, updated_at = now() WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            audit::record(
                &mut tx,
                AuditEntry::new(cu.user.id, AuditAction::AdminAdded, &email),
            )
            .await?;
            None
        }
        None => {
            let created = sqlx::query(
                "INSERT INTO users (email, password_hash, must_change_password, is_admin)
                 VALUES ($1, $2, true, true) ON CONFLICT (email) DO NOTHING",
            )
            .bind(&email)
            .bind(&hash)
            .execute(&mut *tx)
            .await?;
            if created.rows_affected() == 0 {
                return Err(ApiError::conflict("conflict", "帳號剛被建立，請重試"));
            }
            audit::record(
                &mut tx,
                AuditEntry::new(cu.user.id, AuditAction::AdminAdded, &email),
            )
            .await?;
            Some(temporary_password)
        }
    };
    tx.commit().await?;
    Ok(Json(AddAdminResponse {
        email,
        temporary_password: issued,
    }))
}

/// 名單分頁；只給 OpenAPI 描述（泛型的 `Page<T>` 會把項目欄位展開，無法 `$ref`）。
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub(crate) struct RosterPage {
    items: Vec<roster_store::RosterEntry>,
    next_cursor: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/classrooms/{id}/roster",
    tag = "roster",
    summary = "教室的修課名單",
    params(
        ("id" = Uuid, Path, description = "教室 ID"),
        ("limit" = Option<u16>, Query, description = "1–200，預設 50"),
        ("cursor" = Option<String>, Query, description = "前頁 next_cursor"),
    ),
    responses((status = 200, description = "名單分頁，依帳號 UUID 排序", body = RosterPage), (status = 400, description = "invalid_limit / invalid_cursor", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn list_roster(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Query(query): Query<Pagination>,
) -> Result<Json<Page<roster_store::RosterEntry>>, ApiError> {
    let limit = query.limit()?;
    let after: Option<uuid::Uuid> = query.cursor("roster")?;
    let classroom = visible_classroom(&state, &cu, &raw_id).await?;
    let rows =
        roster_store::list_roster(&state.pool, classroom.id, after, (limit + 1) as i64).await?;
    Ok(Json(pagination::page(rows, limit, "roster", |row| row.id)?))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub(crate) struct ImportBody {
    text: String,
}

#[derive(Debug, PartialEq)]
pub struct StudentImportRow {
    pub line: usize,
    pub name: String,
    pub student_number: String,
}

#[derive(Debug, Serialize, PartialEq, utoipa::ToSchema)]
pub struct StudentImportError {
    pub line: usize,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct ParsedStudentRoster {
    pub students: Vec<StudentImportRow>,
    pub invalid: Vec<StudentImportError>,
}

fn csv_fields(line: &str) -> Option<Vec<String>> {
    let mut fields = Vec::new();
    let mut value = String::new();
    let mut chars = line.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    value.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                value.push(c);
            }
        } else if c == ',' {
            fields.push(value.trim().to_owned());
            value.clear();
            closed = false;
        } else if c == '"' && !closed && value.trim().is_empty() {
            value.clear();
            quoted = true;
        } else if c == '"' || (closed && !c.is_whitespace()) {
            return None;
        } else {
            value.push(c);
        }
    }
    if quoted {
        return None;
    }
    fields.push(value.trim().to_owned());
    Some(fields)
}

/// 學號為 8 位數字加 1 個英文字母（與資料庫 CHECK 一致，大小寫皆收）。
pub fn is_valid_student_number(number: &str) -> bool {
    number.len() == 9
        && number.as_bytes()[..8].iter().all(u8::is_ascii_digit)
        && number.as_bytes()[8].is_ascii_alphabetic()
}

/// 每行依序為姓名、學號兩欄；多出來的欄位（含舊格式的電子郵件）整行拒絕，錯誤不回顯個資。
pub fn parse_student_roster(text: &str) -> ParsedStudentRoster {
    let mut result = ParsedStudentRoster::default();
    for (index, line) in text.lines().enumerate() {
        let Some(fields) = csv_fields(line) else {
            result.invalid.push(StudentImportError {
                line: index + 1,
                reason: "invalid_format".to_string(),
            });
            continue;
        };
        if fields.len() > 2 {
            result.invalid.push(StudentImportError {
                line: index + 1,
                reason: "invalid_format".to_string(),
            });
            continue;
        }
        if fields.len() < 2 || fields[0].is_empty() || fields[1].is_empty() {
            result.invalid.push(StudentImportError {
                line: index + 1,
                reason: "missing_fields".to_string(),
            });
            continue;
        }
        // U+FFFD 表示檔案不是 UTF-8、文字已經損毀；姓名以第一次匯入為準，之後改不回來，所以不收
        let name = clean(&fields[0], MAX_PERSON_NAME_CHARS, Lines::Single)
            .filter(|name| !name.contains(char::REPLACEMENT_CHARACTER));
        let (Some(name), true) = (name, is_valid_student_number(&fields[1])) else {
            result.invalid.push(StudentImportError {
                line: index + 1,
                reason: "invalid_format".to_string(),
            });
            continue;
        };
        result.students.push(StudentImportRow {
            line: index + 1,
            name,
            student_number: fields[1].to_ascii_uppercase(),
        });
    }
    result
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ImportResult {
    added: usize,
    existing: usize,
    /// 沒有匯入的總筆數：格式錯誤，或該列是教室的建立者
    errors: usize,
    /// 只列出前 20 筆
    invalid: Vec<StudentImportError>,
    /// 這次新建立的內建帳號與臨時密碼（只在這次回應出現）；信箱已有帳號的不在其中。
    credentials: Vec<Credential>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Credential {
    student_number: String,
    temporary_password: String,
}

pub(crate) async fn is_staff_email(
    state: &AppState,
    conn: &mut sqlx::PgConnection,
    email: &str,
) -> Result<bool, ApiError> {
    if state.config.admin_emails.iter().any(|e| e == email) {
        return Ok(true);
    }
    let (staff,): (bool,) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM teachers WHERE email = $1)
             OR EXISTS (SELECT 1 FROM users WHERE email = $1 AND is_admin)",
    )
    .bind(email)
    .fetch_one(conn)
    .await?;
    Ok(staff)
}

/// 匯入交易共用的 advisory lock 鍵。
pub(crate) const IMPORT_LOCK_KEY: i64 = 393;

#[utoipa::path(
    post,
    path = "/api/classrooms/{id}/roster/import",
    tag = "roster",
    summary = "匯入教室的修課名單（只新增）",
    params(("id" = Uuid, Path, description = "教室 ID")),
    request_body = ImportBody,
    responses((status = 200, description = "匯入結果", body = ImportResult), (status = 400, description = "roster_too_large：一次最多 500 位學生", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn import_roster(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path(raw_id): Path<String>,
    Json(body): Json<ImportBody>,
) -> Result<([(header::HeaderName, &'static str); 1], Json<ImportResult>), ApiError> {
    let classroom = visible_classroom(&state, &cu, &raw_id).await?;
    let rows = body.text.lines().filter(|line| !line.trim().is_empty());
    if rows.count() > MAX_IMPORT_STUDENTS {
        return Err(ApiError::bad_request(
            "roster_too_large",
            "一次最多匯入 500 位學生，請分批匯入",
        ));
    }
    let parsed = parse_student_roster(&body.text);
    let mut added = 0;
    let mut existing = 0;
    let mut invalid = parsed.invalid;
    let mut credentials = Vec::new();
    let mut tx = state.pool.begin().await?;
    // 封存檢查與寫入同一個交易：教室列的共享鎖持續到提交，封存不會插在中間
    crate::classrooms::ensure_writable(&mut *tx, classroom.id).await?;
    // 整批名單、帳號與稽核一起提交，避免失敗時遺失一次性的臨時密碼。
    // 匯入交易序列化，避免兩個教室同時替相同學號或信箱建立帳號。
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(IMPORT_LOCK_KEY)
        .execute(&mut *tx)
        .await?;
    for row in &parsed.students {
        // 電子郵件不經匯入，只由學生自己填寫。
        let user_id = if let Some(id) =
            roster_store::find_import_account(&mut tx, &row.student_number).await?
        {
            id
        } else {
            let temporary_password = password::generate_temporary();
            let hash = hash_blocking(temporary_password.clone()).await?;
            let id = roster_store::create_student(&mut tx, &row.student_number, &row.name, &hash)
                .await?;
            credentials.push(Credential {
                student_number: row.student_number.clone(),
                temporary_password,
            });
            id
        };
        match roster_store::add_user(&mut tx, classroom.id, user_id).await? {
            Enrollment::Added => {
                added += 1;
                audit::record(
                    &mut tx,
                    AuditEntry::new(cu.user.id, AuditAction::RosterAdded, &user_id.to_string()),
                )
                .await?;
            }
            Enrollment::Existing => existing += 1,
            Enrollment::ClassroomOwner => invalid.push(StudentImportError {
                line: row.line,
                reason: "classroom_owner".to_string(),
            }),
        }
    }
    tx.commit().await?;
    let errors = invalid.len();
    invalid.sort_by_key(|error| error.line);
    invalid.truncate(MAX_REPORTED_ERRORS);
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(ImportResult {
            added,
            existing,
            errors,
            invalid,
            credentials,
        }),
    ))
}

#[utoipa::path(
    delete,
    path = "/api/classrooms/{id}/roster/{email}",
    tag = "roster",
    summary = "移出教室名單（資料保留；只影響這間教室）",
    params(
        ("id" = Uuid, Path, description = "教室 ID"),
        ("email" = String, Path, description = "電子郵件")
    ),
    responses((status = 204, description = "已移出"), (status = 404, description = "not_found：教室不存在或不屬於你，或此人不在這間教室的名單內", body = crate::error::ErrorBody), (status = 409, description = "classroom_archived", body = crate::error::ErrorBody), crate::error::CommonErrors)
)]
pub(crate) async fn remove_from_roster(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Path((raw_id, email)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let classroom = visible_classroom(&state, &cu, &raw_id).await?;
    let mut tx = state.pool.begin().await?;
    crate::classrooms::ensure_writable(&mut *tx, classroom.id).await?;
    let user_id = roster_store::remove_user(&mut tx, classroom.id, &email)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let target = if email.contains('@') {
        email.to_lowercase()
    } else {
        user_id.to_string()
    };
    audit::record(
        &mut tx,
        AuditEntry::new(cu.user.id, AuditAction::RosterRemoved, &target),
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
