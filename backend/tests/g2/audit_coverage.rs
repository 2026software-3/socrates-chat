//! 每個寫入端點都要決定寫不寫稽核，每個稽核動作都要能寫進資料庫（#971）。
//!
//! 新增寫入端點時在 [`DECISIONS`] 加一列。標 `Audited` 的端點另外要有整合測試，斷言確實寫入那個動作。

use std::collections::BTreeSet;

use socrates_chat_backend::{
    audit::{self, AuditAction as A, AuditEntry},
    openapi,
};
use sqlx::PgPool;

use Decision::{Audited, Exempt};

enum Decision {
    Audited(&'static [A]),
    Exempt(&'static str),
}

const OWN: &str = "使用者自己的操作或資料（S-02.5、S-14）";
const PENDING: &str = "現行規格不要求，是否納入待 #970 決定";
const READ_ONLY: &str = "不改變受管理的資料（#970 的 E 類）";

const DECISIONS: &[(&str, &str, Decision)] = &[
    (
        "POST",
        "/api/admin/students/{id}/points",
        Audited(&[A::PointsGranted]),
    ),
    // 帳號與登入
    ("POST", "/api/auth/login", Audited(&[A::Login])),
    ("POST", "/api/auth/logout", Exempt(OWN)),
    (
        "POST",
        "/api/auth/change-password",
        Audited(&[A::ChangePassword]),
    ),
    ("PATCH", "/api/me", Exempt(OWN)),
    ("POST", "/api/auth/google/link", Exempt(OWN)),
    ("DELETE", "/api/me/google-link", Audited(&[A::UnlinkGoogle])),
    ("POST", "/api/admin/admins", Audited(&[A::AdminAdded])),
    ("POST", "/api/admin/teachers", Audited(&[A::TeacherAdded])),
    (
        "DELETE",
        "/api/admin/teachers/{email}",
        Audited(&[A::TeacherRemoved]),
    ),
    (
        "POST",
        "/api/admin/users/reset-password",
        Audited(&[A::PasswordReset, A::UnlinkGoogle]),
    ),
    (
        "PUT",
        "/api/admin/users/{id}/status",
        Audited(&[A::AccountDisabled, A::AccountEnabled]),
    ),
    (
        "DELETE",
        "/api/students/{email}",
        Audited(&[A::StudentDeleted]),
    ),
    (
        "PUT",
        "/api/students/{id}/student-number",
        Audited(&[A::StudentNumberCorrected]),
    ),
    // 教室與活動
    ("POST", "/api/classrooms", Exempt(PENDING)),
    (
        "PATCH",
        "/api/classrooms/{id}",
        Audited(&[A::ClassroomArchived, A::ClassroomRestored]),
    ),
    (
        "DELETE",
        "/api/classrooms/{id}",
        Audited(&[A::ClassroomDeleted]),
    ),
    ("PUT", "/api/classrooms/{id}/ai-settings", Exempt(PENDING)),
    (
        "POST",
        "/api/classrooms/{id}/roster/import",
        Audited(&[A::RosterAdded]),
    ),
    (
        "DELETE",
        "/api/classrooms/{id}/roster/{email}",
        Audited(&[A::RosterRemoved]),
    ),
    ("POST", "/api/activities", Exempt(PENDING)),
    ("PATCH", "/api/activities/{id}", Exempt(PENDING)),
    (
        "DELETE",
        "/api/activities/{id}",
        Audited(&[A::ActivityDeleted]),
    ),
    (
        "POST",
        "/api/activities/{id}/archive",
        Audited(&[A::ActivityArchived]),
    ),
    (
        "POST",
        "/api/activities/{id}/unarchive",
        Audited(&[A::ActivityRestored]),
    ),
    ("POST", "/api/activities/{id}/publish", Exempt(PENDING)),
    ("POST", "/api/activities/{id}/close", Exempt(PENDING)),
    (
        "PUT",
        "/api/activities/{id}/topics/{topic_id}/books",
        Exempt(PENDING),
    ),
    ("POST", "/api/dashboard/class/regroup", Exempt(PENDING)),
    // 題目與書目
    ("POST", "/api/topics", Exempt(PENDING)),
    ("PATCH", "/api/topics/{id}", Exempt(PENDING)),
    ("PUT", "/api/topics/{id}/books", Exempt(PENDING)),
    ("PATCH", "/api/topics/{id}/dimensions", Exempt(PENDING)),
    ("POST", "/api/topics/{id}/dimensions/retry", Exempt(PENDING)),
    ("POST", "/api/books", Exempt(PENDING)),
    ("PUT", "/api/books/{id}", Exempt(PENDING)),
    ("DELETE", "/api/books/{id}", Exempt(PENDING)),
    ("PATCH", "/api/books/{id}/status", Exempt(PENDING)),
    ("PUT", "/api/books/{id}/work", Exempt(PENDING)),
    ("PATCH", "/api/book-works/{id}", Exempt(PENDING)),
    ("DELETE", "/api/book-works/{id}", Exempt(PENDING)),
    ("POST", "/api/book-works/{id}/editions", Exempt(PENDING)),
    ("POST", "/api/book-works/{id}/merge", Exempt(PENDING)),
    ("PATCH", "/api/book-works/{id}/status", Exempt(PENDING)),
    // 學生的對話、點數與通知
    ("POST", "/api/conversations", Exempt(OWN)),
    ("DELETE", "/api/conversations/{id}", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/archive", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/unarchive", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/end", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/messages", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/stream", Exempt(OWN)),
    (
        "POST",
        "/api/conversations/{id}/messages/{message_id}/edit",
        Exempt(OWN),
    ),
    ("POST", "/api/conversations/{id}/argument-tree", Exempt(OWN)),
    ("POST", "/api/conversations/{id}/radar/retry", Exempt(OWN)),
    (
        "POST",
        "/api/conversations/{id}/recommendations",
        Exempt(OWN),
    ),
    (
        "POST",
        "/api/conversations/{id}/recommendations/retry",
        Exempt(OWN),
    ),
    ("POST", "/api/conversations/{id}/summary/retry", Exempt(OWN)),
    ("POST", "/api/voice/speech", Exempt(OWN)),
    ("POST", "/api/voice/transcribe", Exempt(OWN)),
    ("POST", "/api/notifications/{id}/read", Exempt(OWN)),
    ("POST", "/api/parts/{id}/purchase", Exempt(OWN)),
    ("PUT", "/api/outfits/{number}", Exempt(OWN)),
    ("PUT", "/api/outfits/{number}/active", Exempt(OWN)),
    ("POST", "/api/tasks/{id}/claim", Exempt(OWN)),
    ("POST", "/api/summaries/{id}/translation", Exempt(PENDING)),
    // 客訴
    ("POST", "/api/complaints", Exempt(OWN)),
    (
        "PATCH",
        "/api/admin/complaints/{id}",
        Audited(&[A::ComplaintResolved, A::ComplaintReopened]),
    ),
    ("POST", "/api/admin/complaints/{id}/resend", Exempt(PENDING)),
    // 遊戲化設定
    (
        "POST",
        "/api/admin/achievements",
        Audited(&[A::AchievementCreated]),
    ),
    (
        "PATCH",
        "/api/admin/achievements/{id}",
        Audited(&[A::AchievementUpdated]),
    ),
    ("PATCH", "/api/admin/parts/{id}", Audited(&[A::PartUpdated])),
    ("PATCH", "/api/admin/tasks/{id}", Audited(&[A::TaskUpdated])),
    // 公告與維護模式
    (
        "POST",
        "/api/admin/announcements",
        Audited(&[A::AnnouncementCreated]),
    ),
    (
        "PATCH",
        "/api/admin/announcements/{id}",
        Audited(&[A::AnnouncementUpdated]),
    ),
    (
        "DELETE",
        "/api/admin/announcements/{id}",
        Audited(&[A::AnnouncementDeleted]),
    ),
    (
        "POST",
        "/api/admin/announcements/{id}/retranslate",
        Audited(&[A::AnnouncementRetranslated]),
    ),
    (
        "PUT",
        "/api/admin/maintenance",
        Audited(&[A::MaintenanceEnabled, A::MaintenanceDisabled]),
    ),
    // API key 與模型
    ("POST", "/api/teacher/keys", Exempt(PENDING)),
    ("PUT", "/api/teacher/keys/{id}", Exempt(PENDING)),
    ("DELETE", "/api/teacher/keys/{id}", Exempt(PENDING)),
    ("POST", "/api/teacher/keys/{id}/test", Exempt(READ_ONLY)),
    (
        "DELETE",
        "/api/admin/teacher-keys/{id}",
        Audited(&[A::TeacherKeyDeleted]),
    ),
    (
        "POST",
        "/api/admin/system-ai/keys",
        Audited(&[A::SystemKeyAdded]),
    ),
    (
        "PUT",
        "/api/admin/system-ai/keys/{id}",
        Audited(&[A::SystemKeyReplaced]),
    ),
    (
        "DELETE",
        "/api/admin/system-ai/keys/{id}",
        Audited(&[A::SystemKeyDeleted]),
    ),
    (
        "POST",
        "/api/admin/system-ai/keys/{id}/test",
        Exempt(READ_ONLY),
    ),
    (
        "PUT",
        "/api/admin/system-ai/model",
        Audited(&[A::SystemAiModelSet]),
    ),
    (
        "DELETE",
        "/api/admin/system-ai/model",
        Audited(&[A::SystemAiModelCleared]),
    ),
    (
        "PUT",
        "/api/admin/system-ai/off-topic-model",
        Audited(&[A::OffTopicModelSet]),
    ),
    (
        "DELETE",
        "/api/admin/system-ai/off-topic-model",
        Audited(&[A::OffTopicModelCleared]),
    ),
    // 語音節點與服務監控
    (
        "POST",
        "/api/admin/voice-nodes",
        Audited(&[A::VoiceNodeCreate]),
    ),
    (
        "PATCH",
        "/api/admin/voice-nodes/{id}",
        Audited(&[A::VoiceNodeUpdate]),
    ),
    (
        "DELETE",
        "/api/admin/voice-nodes/{id}",
        Audited(&[A::VoiceNodeDelete]),
    ),
    (
        "POST",
        "/api/admin/voice-nodes/{id}/rotate-token",
        Audited(&[A::VoiceNodeRotateToken]),
    ),
    (
        "POST",
        "/api/admin/voice-service-nodes",
        Audited(&[A::VoiceServiceNodeCreate]),
    ),
    (
        "PATCH",
        "/api/admin/voice-service-nodes/{id}",
        Audited(&[A::VoiceServiceNodeUpdate]),
    ),
    (
        "DELETE",
        "/api/admin/voice-service-nodes/{id}",
        Audited(&[A::VoiceServiceNodeDelete]),
    ),
    ("POST", "/api/admin/services/check", Exempt(READ_ONLY)),
];

/// 不是由寫入端點產生的動作。
const NOT_FROM_WRITE_ENDPOINTS: [A; 2] = [
    // `GET /api/auth/google/callback`
    A::LinkGoogle,
    // 資料庫函式 `record_database_access()`
    A::DatabaseAccessed,
];

#[test]
fn every_write_endpoint_has_an_audit_decision() {
    let document = serde_json::to_value(openapi::document()).unwrap();
    let mut endpoints = BTreeSet::new();
    for (path, operations) in document["paths"].as_object().unwrap() {
        for method in ["post", "put", "patch", "delete"] {
            if operations.get(method).is_some() {
                endpoints.insert(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    let decided: BTreeSet<_> = DECISIONS
        .iter()
        .map(|(method, path, _)| format!("{method} {path}"))
        .collect();
    assert_eq!(decided.len(), DECISIONS.len(), "DECISIONS 有重複的端點");

    let missing: Vec<_> = endpoints.difference(&decided).collect();
    assert!(
        missing.is_empty(),
        "這些寫入端點還沒決定要不要稽核，請在 DECISIONS 填 Audited 或 Exempt：{missing:#?}"
    );
    let stale: Vec<_> = decided.difference(&endpoints).collect();
    assert!(stale.is_empty(), "DECISIONS 有已經不存在的端點：{stale:#?}");
}

#[test]
fn every_action_belongs_to_an_endpoint_and_exemptions_have_a_reason() {
    let mut used: Vec<A> = NOT_FROM_WRITE_ENDPOINTS.to_vec();
    for (method, path, decision) in DECISIONS {
        match decision {
            Audited(actions) => {
                assert!(!actions.is_empty(), "{method} {path} 沒有寫是哪個動作");
                used.extend(*actions);
            }
            Exempt(reason) => assert!(!reason.is_empty(), "{method} {path} 沒有寫理由"),
        }
    }
    let unused: Vec<_> = A::ALL.iter().filter(|a| !used.contains(a)).collect();
    assert!(unused.is_empty(), "沒有端點使用的稽核動作：{unused:?}");
}

#[sqlx::test]
async fn every_action_is_accepted_by_the_database(pool: PgPool) {
    let actor: uuid::Uuid =
        sqlx::query_scalar("INSERT INTO users (email) VALUES ('actor@example.com') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    let mut rejected = Vec::new();
    for action in A::ALL {
        let mut tx = pool.begin().await.unwrap();
        match audit::record(&mut tx, AuditEntry::new(actor, *action, "合成對象")).await {
            Ok(()) => tx.commit().await.unwrap(),
            Err(_) => rejected.push(action.as_str()),
        }
    }
    assert!(
        rejected.is_empty(),
        "資料庫不接受這些動作，請新增 migration 擴充 audit_logs_action_check：{rejected:?}"
    );
    let stored: BTreeSet<String> = sqlx::query_scalar("SELECT action FROM audit_logs")
        .fetch_all(&pool)
        .await
        .unwrap()
        .into_iter()
        .collect();
    let codes: BTreeSet<String> = A::ALL.iter().map(|a| a.as_str().to_owned()).collect();
    assert_eq!(stored, codes);
}

/// 反過來也要一致：資料庫允許、程式卻沒有的動作，代表 `AuditAction` 漏了一項。
#[sqlx::test]
async fn every_action_the_database_accepts_has_a_variant(pool: PgPool) {
    let rule: String = sqlx::query_scalar(
        "SELECT pg_get_expr(conbin, conrelid) FROM pg_constraint
         WHERE conrelid = 'audit_logs'::regclass AND conname = 'audit_logs_action_check'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let allowed: BTreeSet<&str> = rule.split('\'').skip(1).step_by(2).collect();
    let codes: BTreeSet<&str> = A::ALL.iter().map(|a| a.as_str()).collect();
    assert_eq!(allowed, codes);
}

#[test]
fn audit_logs_are_only_written_through_the_audit_module() {
    fn visit(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs")
                && std::fs::read_to_string(&path)
                    .unwrap()
                    .to_lowercase()
                    .contains("insert into audit_logs")
            {
                found.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }
    let mut found = Vec::new();
    visit(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    assert_eq!(found, ["audit.rs"], "請改用 audit::record");
}
