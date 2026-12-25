use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, FromRow, utoipa::ToSchema)]
pub struct Classroom {
    pub id: Uuid,
    pub name: String,
    pub year_label: Option<String>,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub is_archived: bool,
}

/// 教室列表的一列，包含模型設定提示與教室統計。
#[derive(Debug, Clone, Serialize, FromRow, utoipa::ToSchema)]
pub struct ListedClassroom {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub classroom: Classroom,
    /// 教室不是過渡中、沒封存、也還沒設定對話模型：學生目前無法使用 AI（見 F-40）
    pub ai_model_missing: bool,
    /// 修課名單人數，排除停用帳號。
    pub student_count: i64,
    /// 未封存、已發布且目前在開放期間內的活動數（含開始、不含截止，未設定的界限不限）。
    pub active_activity_count: i64,
    /// 未封存、已發布活動中最近的未來截止時間，含尚未開放的活動，無則為 null。
    #[schema(required)]
    pub next_closes_at: Option<DateTime<Utc>>,
}

#[derive(Debug)]
pub enum ClassroomStoreError {
    NameTaken,
    Database(sqlx::Error),
}

impl From<sqlx::Error> for ClassroomStoreError {
    fn from(error: sqlx::Error) -> Self {
        if is_classroom_name_conflict(&error) {
            Self::NameTaken
        } else {
            Self::Database(error)
        }
    }
}

pub fn is_classroom_name_conflict(error: &sqlx::Error) -> bool {
    error.as_database_error().is_some_and(|db| {
        db.code().as_deref() == Some("23505")
            && db.constraint() == Some("classrooms_normalized_name_unique")
    })
}

pub async fn list(
    pool: &PgPool,
    actor_id: Uuid,
    is_admin: bool,
) -> Result<Vec<ListedClassroom>, sqlx::Error> {
    sqlx::query_as(
        "WITH visible AS (
             SELECT id, name, year_label, description, created_at, updated_at, is_archived, ai_transitional
             FROM classrooms WHERE $1 OR created_by = $2
         ), roster AS (
             SELECT e.classroom_id, count(*) AS student_count
             FROM visible c
             JOIN enrollments e ON e.classroom_id = c.id
             JOIN users u ON u.id = e.user_id
             WHERE u.disabled_at IS NULL
             GROUP BY e.classroom_id
         ), schedule AS (
             SELECT a.classroom_id,
                    count(*) FILTER (WHERE a.opens_at IS NULL OR a.opens_at <= statement_timestamp())
                        AS active_activity_count,
                    min(a.closes_at) AS next_closes_at
             FROM visible c
             JOIN activities a ON a.classroom_id = c.id
             WHERE a.status = 'published' AND NOT a.is_archived
               AND (a.closes_at IS NULL OR a.closes_at > statement_timestamp())
             GROUP BY a.classroom_id
         )
         SELECT c.id, c.name, c.year_label, c.description, c.created_at, c.updated_at, c.is_archived,
                (NOT c.ai_transitional AND NOT c.is_archived
                 AND NOT EXISTS (SELECT 1 FROM classroom_ai_models m WHERE m.classroom_id = c.id))
                    AS ai_model_missing,
                coalesce(r.student_count, 0) AS student_count,
                coalesce(s.active_activity_count, 0) AS active_activity_count,
                s.next_closes_at
         FROM visible c
         LEFT JOIN roster r ON r.classroom_id = c.id
         LEFT JOIN schedule s ON s.classroom_id = c.id
         ORDER BY lower(c.name), c.id",
    )
    .bind(is_admin)
    .bind(actor_id)
    .fetch_all(pool)
    .await
}

pub async fn get_visible<'e>(
    pool: impl sqlx::PgExecutor<'e>,
    id: Uuid,
    actor_id: Uuid,
    is_admin: bool,
) -> Result<Option<Classroom>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name, year_label, description, created_at, updated_at, is_archived
         FROM classrooms
         WHERE id = $1 AND ($2 OR created_by = $3)",
    )
    .bind(id)
    .bind(is_admin)
    .bind(actor_id)
    .fetch_optional(pool)
    .await
}

pub async fn create(
    pool: &PgPool,
    owner_id: Uuid,
    name: &str,
    year_label: Option<&str>,
    description: Option<&str>,
) -> Result<Classroom, ClassroomStoreError> {
    sqlx::query_as(
        "INSERT INTO classrooms (name, year_label, description, created_by)
         VALUES ($1, $2, $3, $4)
         RETURNING id, name, year_label, description, created_at, updated_at, is_archived",
    )
    .bind(name)
    .bind(year_label)
    .bind(description)
    .bind(owner_id)
    .fetch_one(pool)
    .await
    .map_err(Into::into)
}

#[derive(Default)]
pub struct ClassroomChanges {
    pub is_archived: Option<bool>,
    pub name: Option<String>,
    pub year_label: Option<Option<String>>,
    pub description: Option<Option<String>>,
}

pub async fn update_visible<'e>(
    pool: impl sqlx::PgExecutor<'e>,
    id: Uuid,
    actor_id: Uuid,
    is_admin: bool,
    changes: ClassroomChanges,
) -> Result<Option<Classroom>, ClassroomStoreError> {
    if changes.is_archived.is_none()
        && changes.name.is_none()
        && changes.year_label.is_none()
        && changes.description.is_none()
    {
        return get_visible(pool, id, actor_id, is_admin)
            .await
            .map_err(Into::into);
    }

    sqlx::query_as(
        "UPDATE classrooms
         SET name = COALESCE($4, name),
             year_label = CASE WHEN $5 THEN $6 ELSE year_label END,
             description = CASE WHEN $7 THEN $8 ELSE description END,
             is_archived = COALESCE($9, is_archived),
             updated_at = now()
         WHERE id = $1 AND ($2 OR created_by = $3)
         RETURNING id, name, year_label, description, created_at, updated_at, is_archived",
    )
    .bind(id)
    .bind(is_admin)
    .bind(actor_id)
    .bind(changes.name)
    .bind(changes.year_label.is_some())
    .bind(changes.year_label.flatten())
    .bind(changes.description.is_some())
    .bind(changes.description.flatten())
    .bind(changes.is_archived)
    .fetch_optional(pool)
    .await
    .map_err(Into::into)
}

/// 教室學生統計：排除停用帳號與已移出名單的學生。
#[derive(sqlx::FromRow)]
pub struct StudentStatistics {
    pub student_count: i64,
    pub joined_count: i64,
}

pub async fn student_statistics(
    pool: &sqlx::PgPool,
    classroom_id: uuid::Uuid,
) -> Result<StudentStatistics, sqlx::Error> {
    sqlx::query_as(
        r#"
        SELECT
            COUNT(*) AS student_count,
            COUNT(*) FILTER (
                WHERE EXISTS (
                    SELECT 1
                    FROM audit_logs a
                    WHERE a.actor_id = u.id
                      AND a.action = 'login'
                )
            ) AS joined_count
        FROM enrollments e
        JOIN users u ON u.id = e.user_id
        WHERE e.classroom_id = $1
          AND u.disabled_at IS NULL
        "#,
    )
    .bind(classroom_id)
    .fetch_one(pool)
    .await
}
