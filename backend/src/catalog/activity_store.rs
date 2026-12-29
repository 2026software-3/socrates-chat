use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection, PgPool};
use uuid::Uuid;

use crate::pagination::DbTime;

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct Activity {
    pub id: Uuid,
    pub title: String,
    pub description: String,
    #[serde(skip_serializing_if = "crate::catalog::topic_translations::Translations::is_empty")]
    #[sqlx(json, default)]
    pub(crate) translations: crate::catalog::topic_translations::Translations,
    /// 活動題目清單（S-04.7、F-29.1）
    pub topic_ids: Vec<Uuid>,
    /// 相容舊欄位（第一個題目；沒有題目時為 null）
    pub topic_id: Option<Uuid>,
    /// 活動所屬的教室，建立後不可更改（S-14）
    pub classroom_id: Uuid,
    pub status: String,
    /// 封存：學生看不到、不能開新對話，既有對話照舊（S-14）
    pub is_archived: bool,
    pub opens_at: Option<DateTime<Utc>>,
    pub closes_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct ListedActivity {
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub activity: Activity,
    /// 目前修課名單中未停用且在此活動開始過對話的學生數，跨題去重，不要求完成。
    pub students_participating: i64,
    /// 此活動所屬教室目前修課名單中的未停用學生數。
    pub students_total: i64,
}

#[derive(serde::Deserialize, sqlx::Type, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum ActivityStatus {
    Draft,
    Published,
    Closed,
}

pub struct ActivityFilter {
    pub classroom: Option<Uuid>,
    pub archived: bool,
    pub status: Option<ActivityStatus>,
    /// 有值時只列進行中（學生現在能開始對話）且在這個時間之前截止的活動，改依截止時間排序
    pub closes_before: Option<DbTime>,
}

macro_rules! topic_columns {
    () => {
        "COALESCE(tp.ids, ARRAY[]::uuid[]) AS topic_ids, tp.ids[1] AS topic_id"
    };
}

macro_rules! topic_join {
    ($alias:literal) => {
        concat!(
            "LEFT JOIN LATERAL (SELECT array_agg(topic_id ORDER BY position) AS ids
                                FROM activity_topics WHERE activity_id = ",
            $alias,
            ".id) tp ON true "
        )
    };
}

macro_rules! activity_select {
    ($tail:literal) => {
        concat!(
            "SELECT a.id, a.title, a.description, a.translations, ",
            topic_columns!(),
            ", a.classroom_id, a.status, a.is_archived, a.opens_at, a.closes_at, a.created_at
             FROM activities a ",
            topic_join!("a"),
            $tail
        )
    };
}

/// `$filter`、`$order` 用於取一頁（`a` 為活動），`$page_order` 是同一個順序套在取出的頁面 `p`。
macro_rules! list_sql {
    ($filter:literal, $order:literal, $page_order:literal) => {
        concat!(
            // 先取可見活動的一頁，再以同一份有效名單計算分母和分子。
            "WITH page AS (",
            activity_select!(
                "JOIN classrooms cl ON cl.id = a.classroom_id
             WHERE ($1 OR cl.created_by = $2) AND ($3::uuid IS NULL OR a.classroom_id = $3)
               AND a.is_archived = $4 AND ($5::text IS NULL OR a.status = $5) AND "
            ),
            $filter,
            " ORDER BY ",
            $order,
            " LIMIT $8
         ), roster AS (
             SELECT e.classroom_id, e.user_id
             FROM enrollments e JOIN users u ON u.id = e.user_id
             WHERE u.disabled_at IS NULL AND e.classroom_id IN (SELECT classroom_id FROM page)
         ), totals AS (
             SELECT classroom_id, count(*) AS students_total FROM roster GROUP BY classroom_id
         ), participation AS (
             SELECT p.id, count(DISTINCT c.user_id) AS students_participating
             FROM page p
             JOIN conversations c ON c.activity_id = p.id AND c.classroom_id = p.classroom_id
             JOIN roster r ON r.classroom_id = p.classroom_id AND r.user_id = c.user_id
             GROUP BY p.id
         )
         SELECT p.*, coalesce(t.students_total, 0) AS students_total,
                coalesce(n.students_participating, 0) AS students_participating
         FROM page p
         LEFT JOIN totals t ON t.classroom_id = p.classroom_id
         LEFT JOIN participation n ON n.id = p.id
         ORDER BY ",
            $page_order
        )
    };
}

/// 操作者看得到的活動，從 `after`（不含）之後取 `limit` 筆，依 `created_at DESC, id ASC`；
/// `closes_before` 有值時依 `closes_at ASC, id ASC`，`after` 的時間也是截止時間。
/// `classroom` 有值時只看那間教室（呼叫端須先確認教室可見）。
pub async fn list(
    pool: &PgPool,
    actor_id: Uuid,
    is_admin: bool,
    filter: ActivityFilter,
    after: Option<(DbTime, Uuid)>,
    limit: i64,
) -> Result<Vec<ListedActivity>, sqlx::Error> {
    let (after_time, after_id) = after.unzip();
    let sql = if filter.closes_before.is_some() {
        list_sql!(
            "a.status = 'published' AND NOT a.is_archived AND NOT cl.is_archived
               AND (a.opens_at IS NULL OR statement_timestamp() >= a.opens_at)
               AND statement_timestamp() < a.closes_at AND a.closes_at < $9
               AND ($6::timestamptz IS NULL OR (a.closes_at, a.id) > ($6, $7))",
            "a.closes_at ASC, a.id ASC",
            "p.closes_at ASC, p.id ASC"
        )
    } else {
        list_sql!(
            "($6::timestamptz IS NULL
                    OR a.created_at < $6 OR (a.created_at = $6 AND a.id > $7))",
            "a.created_at DESC, a.id ASC",
            "p.created_at DESC, p.id ASC"
        )
    };
    let query = sqlx::query_as(sql)
        .bind(is_admin)
        .bind(actor_id)
        .bind(filter.classroom)
        .bind(filter.archived)
        .bind(filter.status)
        .bind(after_time)
        .bind(after_id)
        .bind(limit);
    match filter.closes_before {
        Some(time) => query.bind(time),
        None => query,
    }
    .fetch_all(pool)
    .await
}

pub async fn get_visible(
    pool: &PgPool,
    id: Uuid,
    actor_id: Uuid,
    is_admin: bool,
) -> Result<Option<Activity>, sqlx::Error> {
    sqlx::query_as(activity_select!(
        "JOIN classrooms cl ON cl.id = a.classroom_id
         WHERE a.id = $1 AND ($2 OR cl.created_by = $3)"
    ))
    .bind(id)
    .bind(is_admin)
    .bind(actor_id)
    .fetch_optional(pool)
    .await
}

pub async fn find_by_id<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    id: Uuid,
) -> Result<Activity, sqlx::Error> {
    sqlx::query_as(activity_select!("WHERE a.id = $1"))
        .bind(id)
        .fetch_one(executor)
        .await
}

pub async fn create_with_schedule<'e>(
    executor: impl sqlx::PgExecutor<'e>,
    classroom_id: Uuid,
    created_by: Uuid,
    title: &str,
    description: &str,
    topic_ids: &[Uuid],
    schedule: (Option<DateTime<Utc>>, Option<DateTime<Utc>>),
) -> Result<Activity, sqlx::Error> {
    let (opens_at, closes_at) = schedule;
    sqlx::query_as(
        "WITH a AS (
            INSERT INTO activities (title, description, classroom_id, created_by, opens_at, closes_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id, title, description, classroom_id, status, is_archived, opens_at, closes_at, created_at
         ),
         ins AS (
            INSERT INTO activity_topics (activity_id, topic_id, position)
            SELECT a.id, t.topic_id, (t.ord - 1)::integer
            FROM a
            CROSS JOIN LATERAL unnest($7::uuid[]) WITH ORDINALITY AS t(topic_id, ord)
         )
         SELECT a.id, a.title, a.description,
                $7::uuid[] AS topic_ids,
                ($7::uuid[])[1] AS topic_id,
                a.classroom_id, a.status, a.is_archived, a.opens_at, a.closes_at, a.created_at
         FROM a",
    )
    .bind(title)
    .bind(description)
    .bind(classroom_id)
    .bind(created_by)
    .bind(opens_at)
    .bind(closes_at)
    .bind(topic_ids)
    .fetch_one(executor)
    .await
}

/// 改變狀態；活動不存在、不在操作者可管理的教室、教室或活動已封存時回 `None`（呼叫端再分辨原因）。
pub async fn set_status_writable(
    pool: &PgPool,
    id: Uuid,
    actor_id: Uuid,
    is_admin: bool,
    status: &str,
) -> Result<Option<Activity>, sqlx::Error> {
    sqlx::query_as(concat!(
        "WITH upd AS (
            UPDATE activities a SET status = $2, updated_at = now()
            FROM classrooms cl
            WHERE a.id = $1 AND cl.id = a.classroom_id AND ($3 OR cl.created_by = $4)
              AND NOT cl.is_archived AND NOT a.is_archived
            RETURNING a.id, a.title, a.description, a.translations, a.classroom_id, a.status, a.is_archived, a.opens_at, a.closes_at, a.created_at
         )
         SELECT u.id, u.title, u.description, u.translations, ",
        topic_columns!(),
        ", u.classroom_id, u.status, u.is_archived, u.opens_at, u.closes_at, u.created_at
         FROM upd u ",
        topic_join!("u")
    ))
    .bind(id)
    .bind(status)
    .bind(is_admin)
    .bind(actor_id)
    .fetch_optional(pool)
    .await
}

macro_rules! student_visible_where {
    ($activity:literal, $classroom:literal, $user_param:literal) => {
        concat!(
            $activity,
            ".status = 'published' AND NOT ",
            $activity,
            ".is_archived AND NOT ",
            $classroom,
            ".is_archived
             AND (",
            $activity,
            ".opens_at IS NULL OR statement_timestamp() >= ",
            $activity,
            ".opens_at)
             AND (",
            $activity,
            ".closes_at IS NULL OR statement_timestamp() < ",
            $activity,
            ".closes_at)
             AND EXISTS (SELECT 1 FROM enrollments e
                         WHERE e.classroom_id = ",
            $activity,
            ".classroom_id AND e.user_id = ",
            $user_param,
            ")"
        )
    };
}

pub async fn list_published_for_student(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<PublishedActivity>, sqlx::Error> {
    sqlx::query_as(concat!(
        "SELECT a.id, a.title, a.description, a.translations, ",
        topic_columns!(),
        ", a.classroom_id, a.status, a.is_archived, a.opens_at, a.closes_at, a.created_at,
           cl.name AS classroom_name,
           NULLIF(BTRIM(",
        crate::auth::store::display_name_sql!("u"),
        "), '') AS publisher_name
         FROM activities a
         JOIN classrooms cl ON cl.id = a.classroom_id
         LEFT JOIN users u ON u.id = a.created_by ",
        topic_join!("a"),
        "WHERE ",
        student_visible_where!("a", "cl", "$1"),
        " ORDER BY a.created_at DESC, a.id"
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

#[derive(Debug, FromRow)]
pub struct PublishedActivity {
    #[sqlx(flatten)]
    pub activity: Activity,
    pub classroom_name: String,
    pub publisher_name: Option<String>,
}

/// 學生在活動中某一題的進度（F-29.6）。
#[derive(Debug, Serialize, FromRow, utoipa::ToSchema)]
pub struct TopicProgress {
    #[sqlx(default)]
    pub title_pending: bool,
    pub topic_id: Uuid,
    pub title: String,
    /// 這位學生在此題的對話；還沒開始為 null
    pub conversation_id: Option<Uuid>,
    /// `active` 或 `ended`；還沒開始為 null
    pub conversation_status: Option<String>,
    /// 此題的總結已產生（S-04.7：完成一題的條件）
    pub summary_ready: bool,
}

/// 學生看到的活動：活動本身加上所屬教室名稱（供前端依教室分組，S-14）、每題進度與整體完成度。
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StudentActivity {
    pub title_pending: bool,
    pub description_pending: bool,
    #[serde(flatten)]
    pub activity: Activity,
    /// 所屬教室名稱；學生看得到的教室資訊只有名稱
    pub classroom_name: String,
    /// 活動建立者（發布人）顯示名稱；帳號已刪除或未設定時為 null
    pub publisher_name: Option<String>,
    /// 依教師排定的順序，每題一筆
    pub topics: Vec<TopicProgress>,
    /// 每一題都有已產生總結的對話才算完成（S-04.7）
    pub completed: bool,
}

pub async fn list_published_with_progress(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<StudentActivity>, sqlx::Error> {
    let activities = list_published_for_student(pool, user_id).await?;
    let ids: Vec<Uuid> = activities.iter().map(|a| a.activity.id).collect();
    let rows: Vec<(Uuid, TopicProgress)> = sqlx::query(
        "SELECT at.activity_id, at.topic_id, t.title,
                conv.id AS conversation_id, conv.status AS conversation_status,
                COALESCE(sm.status = 'ready', false) AS summary_ready
         FROM activity_topics at
         JOIN topics t ON t.id = at.topic_id
         LEFT JOIN conversations conv
                ON conv.activity_id = at.activity_id AND conv.topic_id = at.topic_id
               AND conv.user_id = $1
         LEFT JOIN summaries sm ON sm.conversation_id = conv.id
         WHERE at.activity_id = ANY($2)
         ORDER BY at.activity_id, at.position",
    )
    .bind(user_id)
    .bind(&ids)
    .try_map(|row: sqlx::postgres::PgRow| {
        use sqlx::Row;
        Ok((row.try_get("activity_id")?, TopicProgress::from_row(&row)?))
    })
    .fetch_all(pool)
    .await?;
    let mut by_activity: std::collections::HashMap<Uuid, Vec<TopicProgress>> = Default::default();
    for (activity_id, progress) in rows {
        by_activity.entry(activity_id).or_default().push(progress);
    }
    Ok(activities
        .into_iter()
        .map(|published| {
            let topics = by_activity
                .remove(&published.activity.id)
                .unwrap_or_default();
            let completed = !topics.is_empty() && topics.iter().all(|t| t.summary_ready);
            StudentActivity {
                title_pending: false,
                description_pending: false,
                activity: published.activity,
                classroom_name: published.classroom_name,
                publisher_name: published.publisher_name,
                topics,
                completed,
            }
        })
        .collect())
}

#[derive(Debug, FromRow)]
pub struct Startable {
    pub id: Uuid,
    pub topic_id: Uuid,
    pub classroom_id: Uuid,
    pub title: String,
    pub description: String,
}

/// 找出學生能開始對話的活動（已發布，且學生在活動所屬教室的名單內），並以 `FOR SHARE` 鎖住活動列：
/// 教師修改活動題目清單時會鎖同一列再檢查有沒有對話，所以新對話與題目變更不會同時成立（S-04.7）。
/// 活動不存在、未發布、沒有題目或學生不在名單內都回 `None`，呼叫端不應區分原因，以免外露資源是否存在。
pub async fn find_startable(
    conn: &mut PgConnection,
    id: Uuid,
    user_id: Uuid,
) -> Result<Option<Startable>, sqlx::Error> {
    find_startable_topic(conn, id, user_id, None).await
}

/// 指定題目必須屬於活動；未指定時暫時沿用舊客戶端的第一題行為。
pub async fn find_startable_topic(
    conn: &mut PgConnection,
    id: Uuid,
    user_id: Uuid,
    topic_id: Option<Uuid>,
) -> Result<Option<Startable>, sqlx::Error> {
    sqlx::query_as(
        "SELECT a.id, ft.topic_id, a.classroom_id,
                t.title,
                CASE WHEN $3::uuid IS NULL THEN a.description ELSE t.description END
         FROM activities a
         JOIN LATERAL (SELECT topic_id FROM activity_topics
                       WHERE activity_id = a.id AND ($3::uuid IS NULL OR topic_id = $3)
                       ORDER BY position LIMIT 1) ft ON true
         JOIN topics t ON t.id = ft.topic_id
         JOIN classrooms cl ON cl.id = a.classroom_id
         WHERE a.id = $1 AND a.status = 'published' AND NOT a.is_archived AND NOT cl.is_archived
           AND (a.opens_at IS NULL OR statement_timestamp() >= a.opens_at)
           AND (a.closes_at IS NULL OR statement_timestamp() < a.closes_at)
           AND EXISTS (SELECT 1 FROM enrollments e
                       WHERE e.classroom_id = a.classroom_id AND e.user_id = $2)
         FOR SHARE OF a, cl",
    )
    .bind(id)
    .bind(user_id)
    .bind(topic_id)
    .fetch_optional(conn)
    .await
}

/// 封存或復原活動；呼叫端已在交易內鎖住該列並確認操作者可管理。
pub async fn set_archived<'e>(
    conn: impl sqlx::PgExecutor<'e>,
    id: Uuid,
    archived: bool,
) -> Result<Activity, sqlx::Error> {
    sqlx::query_as(concat!(
        "WITH upd AS (
            UPDATE activities SET is_archived = $2, updated_at = now() WHERE id = $1
            RETURNING id, title, description, translations, classroom_id, status, is_archived, opens_at, closes_at, created_at
         )
         SELECT u.id, u.title, u.description, u.translations, ",
        topic_columns!(),
        ", u.classroom_id, u.status, u.is_archived, u.opens_at, u.closes_at, u.created_at
         FROM upd u ",
        topic_join!("u")
    ))
    .bind(id)
    .bind(archived)
    .fetch_one(conn)
    .await
}

/// 檢查學生是否可見該活動下的指定題目（與 `list_published_for_student` 相同的發布、封存、時間與入班條件）。
pub async fn is_activity_topic_visible_to_student(
    pool: &PgPool,
    activity_id: Uuid,
    topic_id: Uuid,
    user_id: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "SELECT EXISTS (
            SELECT 1
            FROM activities a
            JOIN classrooms cl ON cl.id = a.classroom_id
            JOIN activity_topics at ON at.activity_id = a.id AND at.topic_id = $2
            WHERE a.id = $1
              AND ",
        student_visible_where!("a", "cl", "$3"),
        ")"
    ))
    .bind(activity_id)
    .bind(topic_id)
    .bind(user_id)
    .fetch_one(pool)
    .await
}
