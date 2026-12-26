//! 稽核日誌的唯一寫入入口（F-22.1、#971）。
//!
//! 新增動作時：在 [`AuditAction`] 加一列，並新增 migration 擴充 `audit_logs_action_check`；
//! 新增寫入端點時：在 `tests/g2/audit_coverage.rs` 的表填上要不要稽核。漏了任一項測試會失敗。
//!
//! `record_database_access()` 是資料庫直接存取的登記入口，應用程式看不到，所以不經過這裡。

use serde::Serialize;
use serde_json::Value;
use sqlx::PgTransaction;
use uuid::Uuid;

macro_rules! audit_actions {
    ($($variant:ident => $code:literal,)+) => {
        /// 稽核動作。字串代碼已存進資料庫，不能改名。
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum AuditAction {
            $($variant,)+
        }

        impl AuditAction {
            pub const ALL: &[Self] = &[$(Self::$variant,)+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $code,)+
                }
            }
        }
    };
}

audit_actions! {
    Login => "login",
    ChangePassword => "change_password",
    PasswordReset => "password_reset",
    LinkGoogle => "link_google",
    UnlinkGoogle => "unlink_google",
    AccountDisabled => "account_disabled",
    AccountEnabled => "account_enabled",
    StudentDeleted => "student_deleted",
    StudentNumberCorrected => "student_number_corrected",
    AdminAdded => "admin_added",
    TeacherAdded => "teacher_added",
    TeacherRemoved => "teacher_removed",
    TeacherKeyDeleted => "teacher_key_deleted",
    RosterAdded => "roster_added",
    RosterRemoved => "roster_removed",
    ClassroomArchived => "classroom_archived",
    ClassroomRestored => "classroom_restored",
    ClassroomDeleted => "classroom_deleted",
    ActivityArchived => "activity_archived",
    ActivityRestored => "activity_restored",
    ActivityDeleted => "activity_deleted",
    AchievementCreated => "achievement_created",
    AchievementUpdated => "achievement_updated",
    TaskUpdated => "task_updated",
    PartUpdated => "part_updated",
    AnnouncementCreated => "announcement_created",
    AnnouncementUpdated => "announcement_updated",
    AnnouncementDeleted => "announcement_deleted",
    AnnouncementRetranslated => "announcement_retranslated",
    MaintenanceEnabled => "maintenance_enabled",
    MaintenanceDisabled => "maintenance_disabled",
    ComplaintResolved => "complaint_resolved",
    ComplaintReopened => "complaint_reopened",
    SystemAiModelSet => "system_ai_model_set",
    SystemAiModelCleared => "system_ai_model_cleared",
    SystemKeyAdded => "system_key_added",
    SystemKeyReplaced => "system_key_replaced",
    SystemKeyDeleted => "system_key_deleted",
    OffTopicModelSet => "off_topic_model_set",
    OffTopicModelCleared => "off_topic_model_cleared",
    VoiceNodeCreate => "voice_node_create",
    VoiceNodeUpdate => "voice_node_update",
    VoiceNodeRotateToken => "voice_node_rotate_token",
    VoiceNodeDelete => "voice_node_delete",
    VoiceServiceNodeCreate => "voice_service_node_create",
    VoiceServiceNodeUpdate => "voice_service_node_update",
    VoiceServiceNodeDelete => "voice_service_node_delete",
    DatabaseAccessed => "database_accessed",
}

/// 一筆稽核紀錄。`target` 是對象的識別（電子郵件、名稱或識別碼），不可放對話、密碼或金鑰內容（S-02.2）。
pub struct AuditEntry<'a> {
    actor: Uuid,
    action: AuditAction,
    target: &'a str,
    reason: Option<&'a str>,
    item_count: Option<i64>,
    old_value: Option<Value>,
    new_value: Option<Value>,
}

impl<'a> AuditEntry<'a> {
    pub const fn new(actor: Uuid, action: AuditAction, target: &'a str) -> Self {
        Self {
            actor,
            action,
            target,
            reason: None,
            item_count: None,
            old_value: None,
            new_value: None,
        }
    }

    #[must_use]
    pub const fn reason(mut self, reason: Option<&'a str>) -> Self {
        self.reason = reason;
        self
    }

    #[must_use]
    pub const fn item_count(mut self, count: i64) -> Self {
        self.item_count = Some(count);
        self
    }

    /// 設定類操作修改前後的值；新增時沒有修改前的值。
    #[must_use]
    pub fn values<T: Serialize>(mut self, old: Option<&T>, new: &T) -> Self {
        let json = |v: &T| serde_json::to_value(v).expect("audited value serializes");
        self.old_value = old.map(json);
        self.new_value = Some(json(new));
        self
    }
}

/// 寫入一筆稽核紀錄。只接受交易，讓紀錄與業務變更一起提交或一起復原。
pub async fn record(tx: &mut PgTransaction<'_>, entry: AuditEntry<'_>) -> Result<(), sqlx::Error> {
    let action = entry.action.as_str();
    // 前後值的欄位比 audit_logs 晚加入：沒有值時不提到它們，升級測試才能用目前的程式操作舊結構
    let sql = if entry.new_value.is_some() {
        "INSERT INTO audit_logs (actor_id, action, target_email, reason, item_count, old_value, new_value)
         VALUES ($1, $2, $3, $4, $5, $6, $7)"
    } else {
        "INSERT INTO audit_logs (actor_id, action, target_email, reason, item_count)
         VALUES ($1, $2, $3, $4, $5)"
    };
    let mut query = sqlx::query(sql)
        .bind(entry.actor)
        .bind(action)
        .bind(entry.target)
        .bind(entry.reason)
        .bind(entry.item_count.map(|n| n as i32));
    if let Some(new_value) = entry.new_value {
        query = query.bind(entry.old_value).bind(new_value);
    }
    query.execute(&mut **tx).await?;
    // 只記操作者 UUID、固定動作代碼與數量，絕不記 target（可能含電子郵件）、reason 或修改前後的值（S-02.2）
    tracing::info!(actor_id = %entry.actor, action, item_count = entry.item_count, "audit event recorded");
    Ok(())
}
