use chrono::Duration;

/// 有效顯示名稱的唯一解析點（#548）：自訂名稱優先，沒有就用名單匯入的姓名。
/// `display_name` 只存使用者自訂（教師、管理者則包含 Google 提供）的名稱，寫入時不複製匯入姓名；
/// 所有讀取顯示名稱的查詢都用這個巨集，不要直接選 `display_name`。
/// 用法：`concat!("SELECT ", display_name_sql!("u"), " AS display_name FROM users u")`；
/// 不帶參數時不加資料表前綴。
macro_rules! display_name_sql {
    () => {
        "COALESCE(display_name, imported_name)"
    };
    ($table:literal) => {
        concat!(
            "COALESCE(",
            $table,
            ".display_name, ",
            $table,
            ".imported_name)"
        )
    };
}
pub(crate) use display_name_sql;

/// 寫入 Google 提供的名稱時的 `display_name` 值運算式（綁定參數固定為 `$3`）：
/// 只補給沒有匯入姓名的帳號（教師、管理者）；學生保持原值，由 `display_name_sql!` 解析成匯入姓名。
macro_rules! google_display_name_sql {
    () => {
        "CASE WHEN imported_name IS NULL THEN COALESCE(display_name, $3) ELSE display_name END"
    };
}

mod oauth_state;
mod passwords;
mod sessions;
mod users;

pub use oauth_state::{
    LoginState, peek_link_user, save_link_state, save_login_state, take_link_state,
    take_login_state,
};
pub use passwords::{
    NewLocks, PasswordAccount, clear_login_failures_for, clear_login_failures_of_user,
    clear_password_attempts, find_password_account, has_password, is_locked, login_key,
    normalize_login_input, password_hash_of, record_login_failure, reset_password,
    reset_password_by_student_number, set_password, set_password_in, try_charge_password_attempt,
};
pub use sessions::{
    Session, SessionUser, create_password_session, create_session, delete_other_sessions,
    delete_session, delete_sessions_except, find_active_session,
};
pub use users::{
    EnrolledClassroom, LinkOutcome, User, bootstrap_admins, enrolled_classrooms,
    has_student_number, initialize_language, link_google, unlink_google, upsert_user,
};

pub const SESSION_IDLE_TTL: Duration = Duration::days(7);
/// `last_seen_at` 距上次寫入未滿這段時間時不再寫入（S-08.2）：每個已登入的請求都會查 session，
/// 不必每次都多一筆寫入。閒置期限因此最多提早這麼久到期。
pub const SESSION_TOUCH_INTERVAL: Duration = Duration::minutes(1);
pub const SESSION_ABSOLUTE_TTL: Duration = Duration::days(30);
pub const LOGIN_STATE_TTL: Duration = Duration::minutes(10);
pub const MAX_LOGIN_FAILURES: i32 = 5;
/// 同一信箱不論來源 IP，累計失敗幾次後在所有 IP 鎖定（分散式猜密碼的上限）。
pub const MAX_EMAIL_LOGIN_FAILURES: i32 = 30;
pub const LOGIN_LOCK_DURATION: Duration = Duration::minutes(15);
