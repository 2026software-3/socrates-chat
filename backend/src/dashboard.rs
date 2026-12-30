use std::collections::{BTreeMap, HashSet};

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{RequireStudent, RequireTeacher},
    classrooms::roster_store,
    classrooms::{ClassroomFilter, filtered_classroom},
    error::ApiError,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/dashboard/me", get(personal))
        .route("/api/dashboard/class", get(class))
}

#[derive(Serialize, FromRow, utoipa::ToSchema)]
pub(crate) struct RecentRow {
    conversation_id: Uuid,
    title: String,
    title_pending: bool,
    ended_at: Option<DateTime<Utc>>,
    turn_count: i32,
    stance: Option<String>,
    /// 學生最終主張的一句短句（AI 寫的，暫定）
    claim: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Personal {
    total_conversations: i64,
    total_turns: i64,
    /// 已產生總結的對話數
    completed: i64,
    /// 進行中的對話數（status = 'active'）
    in_progress: i64,
    /// 近 30 天建立的對話場數（含個人練習與教室活動）
    conversations_30d: i64,
    /// 近 7 天建立的對話場數（含個人練習與教室活動）
    conversations_7d: i64,
    /// 累積獲得點數（只加總正數 delta，不含管理者調整）
    points_earned: i64,
    /// 最近完成的 10 場，新的在前
    recent: Vec<RecentRow>,
}

#[derive(FromRow)]
struct PersonalCounts {
    total_conversations: i64,
    total_turns: i64,
    completed: i64,
    in_progress: i64,
    conversations_30d: i64,
    conversations_7d: i64,
    points_earned: i64,
}

#[utoipa::path(
    get,
    path = "/api/dashboard/me",
    tag = "dashboard",
    summary = "個人儀表板",
    params(("language" = Option<String>, Query, description = "題名顯示語言")),
    responses((status = 200, description = "個人統計", body = Personal))
)]
pub(crate) async fn personal(
    RequireStudent(cu): RequireStudent,
    State(state): State<AppState>,
    Query(query): Query<crate::catalog::CatalogLanguage>,
) -> Result<Json<Personal>, ApiError> {
    let language = crate::catalog::display_language(query.language.as_deref(), &cu.user.language)?;
    let (counts, recent): (PersonalCounts, Vec<RecentRow>) = tokio::try_join!(
        sqlx::query_as::<_, PersonalCounts>(
            "SELECT count(*) AS total_conversations,
                    COALESCE(sum(turn_count), 0)::bigint AS total_turns,
                    (SELECT count(*) FROM summaries s
                     JOIN conversations c ON c.id = s.conversation_id
                     WHERE c.user_id = $1 AND s.status = 'ready') AS completed,
                    count(*) FILTER (WHERE status = 'active') AS in_progress,
                    count(*) FILTER (WHERE created_at >= now() - interval '30 days') AS conversations_30d,
                    count(*) FILTER (WHERE created_at >= now() - interval '7 days') AS conversations_7d,
                    (SELECT COALESCE(sum(delta), 0)::bigint
                     FROM point_ledger
                     WHERE user_id = $1 AND delta > 0
                       AND source_type <> 'admin_adjustment') AS points_earned
             FROM conversations WHERE user_id = $1",
        )
        .bind(cu.user.id)
        .fetch_one(&state.pool),
        sqlx::query_as(
            "SELECT c.id AS conversation_id,
                    COALESCE(t.translations -> ($2::text) ->> 'title', c.title) AS title,
                    ($2 <> 'zh-TW' AND t.id IS NOT NULL AND t.translations -> ($2::text) ->> 'title' IS NULL) AS title_pending,
                    c.ended_at, c.turn_count,
                    s.stance, s.claim
             FROM summaries s JOIN conversations c ON c.id = s.conversation_id
             LEFT JOIN topics t ON t.id = c.topic_id
             WHERE c.user_id = $1 AND s.status = 'ready'
             ORDER BY c.ended_at DESC NULLS LAST, c.id
             LIMIT 10",
        )
        .bind(cu.user.id)
        .bind(language)
        .fetch_all(&state.pool),
    )?;
    Ok(Json(Personal {
        total_conversations: counts.total_conversations,
        total_turns: counts.total_turns,
        completed: counts.completed,
        in_progress: counts.in_progress,
        conversations_30d: counts.conversations_30d,
        conversations_7d: counts.conversations_7d,
        points_earned: counts.points_earned,
        recent,
    }))
}

/// 一個主張群組：AI 把意思相近的主張歸成一群並命名（暫定）。
#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ClaimGroupView {
    /// 群組名稱（AI 命名，用對話語言）；`other` 為 `true` 時沒有名稱，前端顯示「其他」
    name: Option<String>,
    other: bool,
    /// 「未明確表態」群（三種語言都算）：不併入「其他」，這些人已算在 `students_without_position`，不可重複加總
    no_position: bool,
    count: i64,
    /// 這群人的核心理由（AI 總結的文字，不含姓名與對話原文），最多 5 則、去重
    reasons: Vec<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ActivityDistribution {
    activity_id: Uuid,
    title: String,
    /// 已產生總結的對話數，並非完成全部題目的學生數。
    completed: i64,
    /// 依教師設定的題目順序，包含尚無總結的題目。
    topics: Vec<TopicDistribution>,
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct TopicDistribution {
    topic_id: Uuid,
    title: String,
    /// 本題已產生總結的對話數。
    completed: i64,
    /// 本活動本題有 ready 總結的學生人數，每人只計一次。
    students_participating: i64,
    /// 總結主張明確標記為「未明確表態」的學生人數。已分組者也在 claims 中，不可重複加總。
    students_without_position: i64,
    /// 主張群依人數排序，超過六群後併入其他；「未明確表態」群排在最後，不佔六群名額。
    claims: Vec<ClaimGroupView>,
    /// 有實質主張但尚未分組的場數，不含未明確表態或缺少主張的總結。
    ungrouped: i64,
}

const MAX_GROUPS: usize = 6;
const MAX_REASONS: usize = 5;

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct Class {
    /// 教師一律為 `false`
    masked: bool,
    students_total: i64,
    /// 至少完成一場活動對話的學生數
    students_participating: i64,
    /// 全部活動已完成的對話數
    completed: i64,
    /// 依活動分組，完成場數多的在前
    activities: Vec<ActivityDistribution>,
}

/// 依身分回傳不同內容：教師取得論點分布，管理者只取得參與人數。以 `masked` 分辨。
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
pub(crate) enum ClassDashboard {
    Teacher(Class),
    Admin(ClassParticipation),
}

/// 管理者的班級參與概況：只有人數，沒有主張、理由、分組與未表態的數字（S-02.2）。
#[derive(Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClassParticipation {
    /// 管理者一律為 `true`：主張與分析結果被遮蔽，參與人數仍是真實數字
    masked: bool,
    students_total: i64,
    /// 至少完成一場活動對話的學生數，計算範圍與教師端相同
    students_participating: i64,
    /// 排序與教師端相同
    activities: Vec<ActivityParticipation>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActivityParticipation {
    activity_id: Uuid,
    title: String,
    /// 依教師設定的題目順序，包含尚無人參與的題目
    topics: Vec<TopicParticipation>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct TopicParticipation {
    topic_id: Uuid,
    title: String,
    /// 本活動本題有 ready 總結的學生人數，每人只計一次；含事後被移出名單的學生，可能大於 `students_total`
    students_participating: i64,
}

#[derive(FromRow)]
struct TopicParticipationRow {
    activity_id: Uuid,
    activity_title: String,
    topic_id: Uuid,
    topic_title: String,
    students_participating: i64,
}

#[derive(FromRow)]
struct ClassRow {
    user_id: Uuid,
    activity_id: Uuid,
    topic_id: Option<Uuid>,
    claim: Option<String>,
    reasons: Option<String>,
    group_name: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/dashboard/class",
    tag = "dashboard",
    summary = "各活動的論點分布（教師）與參與人數（管理者）",
    params(("classroom_id" = Option<Uuid>, Query, description = "只看這間教室；不是自己管理的教室回 404。沒帶時涵蓋自己管理的所有教室")),
    responses((status = 200, description = "班級統計。教師取得各活動逐題的論點分布、參與和未表態人數；管理者的 `masked` 為 `true`，只取得參與人數", body = ClassDashboard), crate::error::CommonErrors)
)]
pub(crate) async fn class(
    RequireTeacher(cu): RequireTeacher,
    State(state): State<AppState>,
    Query(filter): Query<ClassroomFilter>,
) -> Result<Json<ClassDashboard>, ApiError> {
    let classroom = filtered_classroom(&state, &cu, &filter).await?;
    let students_total = async {
        match classroom {
            Some(id) => roster_store::count_in_classroom(&state.pool, id).await,
            None => roster_store::count_students(&state.pool, cu.user.id, cu.roles.admin).await,
        }
    };
    if cu.roles.admin {
        let (students_total, (students_participating, activities)) =
            tokio::try_join!(students_total, participation(&state.pool, classroom))?;
        return Ok(Json(ClassDashboard::Admin(ClassParticipation {
            masked: true,
            students_total,
            students_participating,
            activities,
        })));
    }
    // 只有學生會有對話；事後被移出名單或改成教師也不影響已完成的對話（S-01.4）。
    // 內連接教室與活動：從題目庫開始的個人練習不屬於任何教室，教師看不到，也不納入統計（S-02.1、S-14）。
    let rows = sqlx::query_as::<_, ClassRow>(
        "SELECT c.user_id, c.activity_id, c.topic_id,
                s.claim, s.reasons, g.name AS group_name
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         JOIN classrooms cl ON cl.id = c.classroom_id AND cl.created_by = $1
         JOIN activities a ON a.id = c.activity_id
         LEFT JOIN claim_groups g ON g.id = s.claim_group_id
              AND g.activity_id = c.activity_id AND g.topic_id = c.topic_id
         WHERE s.status = 'ready' AND ($2::uuid IS NULL OR c.classroom_id = $2)
         ORDER BY c.ended_at, s.conversation_id",
    )
    .bind(cu.user.id)
    .bind(classroom)
    .fetch_all(&state.pool);
    let topic_rows = sqlx::query_as::<_, (Uuid, String, Uuid, String)>(
        "SELECT a.id, a.title, t.id, t.title
         FROM activities a JOIN classrooms cl ON cl.id = a.classroom_id
         JOIN activity_topics at ON at.activity_id = a.id
         JOIN topics t ON t.id = at.topic_id
         WHERE cl.created_by = $1 AND ($2::uuid IS NULL OR cl.id = $2)
         ORDER BY a.id, at.position",
    )
    .bind(cu.user.id)
    .bind(classroom)
    .fetch_all(&state.pool);
    let (students_total, rows, topic_rows) = tokio::try_join!(students_total, rows, topic_rows)?;
    let (students_participating, activities) = aggregate_class_rows(&rows, topic_rows);
    Ok(Json(ClassDashboard::Teacher(Class {
        masked: false,
        students_total,
        students_participating,
        completed: rows.len() as i64,
        activities,
    })))
}

/// 管理者的參與人數。範圍、排序與教師端相同，但只在資料庫內計數，不讀出主張、理由與分組。
async fn participation(
    pool: &PgPool,
    classroom: Option<Uuid>,
) -> Result<(i64, Vec<ActivityParticipation>), sqlx::Error> {
    let total = sqlx::query_scalar(
        "SELECT count(DISTINCT c.user_id)
         FROM summaries s
         JOIN conversations c ON c.id = s.conversation_id
         JOIN classrooms cl ON cl.id = c.classroom_id
         JOIN activities a ON a.id = c.activity_id
         WHERE s.status = 'ready' AND ($1::uuid IS NULL OR c.classroom_id = $1)",
    )
    .bind(classroom)
    .fetch_one(pool);
    let rows = sqlx::query_as::<_, TopicParticipationRow>(
        "WITH done AS (
             SELECT c.activity_id, c.topic_id, c.user_id
             FROM summaries s JOIN conversations c ON c.id = s.conversation_id
             WHERE s.status = 'ready' AND c.activity_id IS NOT NULL
               AND ($1::uuid IS NULL OR c.classroom_id = $1)
         ), per_activity AS (
             SELECT activity_id, count(*) AS completed FROM done GROUP BY activity_id
         ), per_topic AS (
             SELECT activity_id, topic_id, count(DISTINCT user_id) AS students
             FROM done GROUP BY activity_id, topic_id
         )
         SELECT a.id AS activity_id, a.title AS activity_title,
                t.id AS topic_id, t.title AS topic_title,
                COALESCE(pt.students, 0) AS students_participating
         FROM activities a
         JOIN activity_topics at ON at.activity_id = a.id
         JOIN topics t ON t.id = at.topic_id
         LEFT JOIN per_activity pa ON pa.activity_id = a.id
         LEFT JOIN per_topic pt ON pt.activity_id = a.id AND pt.topic_id = t.id
         WHERE $1::uuid IS NULL OR a.classroom_id = $1
         ORDER BY COALESCE(pa.completed, 0) DESC, a.title COLLATE \"C\", a.id, at.position",
    )
    .bind(classroom)
    .fetch_all(pool);
    let (total, rows) = tokio::try_join!(total, rows)?;
    let mut activities: Vec<ActivityParticipation> = Vec::new();
    for row in rows {
        let topic = TopicParticipation {
            topic_id: row.topic_id,
            title: row.topic_title,
            students_participating: row.students_participating,
        };
        match activities.last_mut() {
            Some(activity) if activity.activity_id == row.activity_id => {
                activity.topics.push(topic)
            }
            _ => activities.push(ActivityParticipation {
                activity_id: row.activity_id,
                title: row.activity_title,
                topics: vec![topic],
            }),
        }
    }
    Ok((total, activities))
}

fn aggregate_class_rows(
    rows: &[ClassRow],
    topic_rows: Vec<(Uuid, String, Uuid, String)>,
) -> (i64, Vec<ActivityDistribution>) {
    let mut by_topic: BTreeMap<(Uuid, Uuid), TopicAcc> = BTreeMap::new();
    for (activity, _, topic, title) in &topic_rows {
        by_topic.insert(
            (*activity, *topic),
            TopicAcc {
                title: title.clone(),
                ..TopicAcc::default()
            },
        );
    }
    let mut participants = HashSet::new();
    let mut completed_by_activity: BTreeMap<Uuid, i64> = BTreeMap::new();
    for r in rows {
        participants.insert(r.user_id);
        *completed_by_activity.entry(r.activity_id).or_default() += 1;
        let Some(topic) = r
            .topic_id
            .and_then(|id| by_topic.get_mut(&(r.activity_id, id)))
        else {
            continue;
        };
        topic.completed += 1;
        topic.participants.insert(r.user_id);
        let Some(claim) = r.claim.as_deref().filter(|c| !c.trim().is_empty()) else {
            continue;
        };
        // 依總結原始主張判斷，避免受分組進度、重新分組或併入「其他」影響。
        let no_position = crate::ai::is_no_clear_claim(claim);
        if no_position {
            topic.without_position.insert(r.user_id);
        }
        // 主張和群組對不上時以主張為準，每場只算在一段：未表態者不留在實質主張群，未表態群裡的實質主張視為尚未分組。
        match &r.group_name {
            Some(name) if crate::ai::is_no_clear_claim(name) == no_position => topic
                .groups
                .entry(name.clone())
                .or_default()
                .add(r.reasons.as_deref()),
            _ if !no_position => topic.ungrouped += 1,
            _ => {}
        }
    }
    let mut by_activity: BTreeMap<Uuid, ActivityDistribution> = BTreeMap::new();
    for (id, title, topic_id, _) in topic_rows {
        let topic = by_topic
            .remove(&(id, topic_id))
            .expect("activity topic initialized")
            .finish(topic_id);
        let activity = by_activity
            .entry(id)
            .or_insert_with(|| ActivityDistribution {
                activity_id: id,
                title,
                completed: completed_by_activity.get(&id).copied().unwrap_or(0),
                topics: vec![],
            });
        activity.topics.push(topic);
    }
    let mut activities: Vec<_> = by_activity.into_values().collect();
    activities.sort_by(|a, b| {
        b.completed
            .cmp(&a.completed)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.activity_id.cmp(&b.activity_id))
    });
    (participants.len() as i64, activities)
}

#[derive(Default)]
struct TopicAcc {
    title: String,
    participants: HashSet<Uuid>,
    without_position: HashSet<Uuid>,
    completed: i64,
    groups: BTreeMap<String, GroupAcc>,
    ungrouped: i64,
}

#[derive(Default)]
struct GroupAcc {
    count: i64,
    reasons: Vec<String>,
}

impl GroupAcc {
    fn add(&mut self, reasons: Option<&str>) {
        self.count += 1;
        self.push_reason(reasons);
    }

    fn push_reason(&mut self, reason: Option<&str>) {
        let Some(r) = reason.map(str::trim).filter(|r| !r.is_empty()) else {
            return;
        };
        if self.reasons.len() < MAX_REASONS && !self.reasons.iter().any(|x| x == r) {
            self.reasons.push(r.chars().take(300).collect());
        }
    }
}

impl TopicAcc {
    fn finish(self, topic_id: Uuid) -> TopicDistribution {
        let mut groups: Vec<(String, GroupAcc)> = self.groups.into_iter().collect();
        groups.sort_by(|a, b| b.1.count.cmp(&a.1.count).then_with(|| a.0.cmp(&b.0)));
        let (no_position, stated): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .partition(|(name, _)| crate::ai::is_no_clear_claim(name));
        let named = |no_position: bool| {
            move |(name, g): (String, GroupAcc)| ClaimGroupView {
                name: Some(name),
                other: false,
                no_position,
                count: g.count,
                reasons: g.reasons,
            }
        };
        let mut stated = stated.into_iter();
        let mut claims: Vec<ClaimGroupView> =
            stated.by_ref().take(MAX_GROUPS).map(named(false)).collect();
        let mut rest = GroupAcc::default();
        for (_, g) in stated {
            rest.count += g.count;
            for r in g.reasons {
                rest.push_reason(Some(&r));
            }
        }
        if rest.count > 0 {
            claims.push(ClaimGroupView {
                name: None,
                other: true,
                no_position: false,
                count: rest.count,
                reasons: rest.reasons,
            });
        }
        claims.extend(no_position.into_iter().map(named(true)));
        TopicDistribution {
            topic_id,
            title: self.title,
            completed: self.completed,
            students_participating: self.participants.len() as i64,
            students_without_position: self.without_position.len() as i64,
            claims,
            ungrouped: self.ungrouped,
        }
    }
}
