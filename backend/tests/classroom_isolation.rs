//! F-28.6 跨教室資料隔離與授權驗證（S-14、S-01.3、S-02.1、S-08.2）。只使用合成資料。
//!
//! 其他測試檔各自驗證單一功能的權限；這裡把所有教室範圍、活動範圍與對話範圍的端點
//! 對每一種身分逐一掃過，確認：未登入、名單外與停用帳號一律被拒；別班的資源與不存在的
//! 資源回應完全相同；教師碰不到個人練習；教室封存後所有寫入都被擋下；錯誤回應不外露內容。

mod common;

use axum::{Router, http::StatusCode};
use common::*;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

const NOPE: &str = "00000000-0000-4000-8000-000000000000";
/// `common::seed_classroom` 替教師 A 建立的教室名稱。
const A_ROOM_NAME: &str = "測試教室";
const A_ACTIVITY_TITLE: &str = "A 班活動";
const B_ROOM_NAME: &str = "B 班";
const B_ACTIVITY_TITLE: &str = "B 班活動";
const B_EMAIL: &str = "bee@example.com";
const PEER_EMAIL: &str = "peer@example.com";

async fn add_teacher(app: &Router, admin: &str, sub: &str, email: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/admin/teachers",
            Some(admin),
            Some(json!({"email": email})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    login_as(app, sub, email).await
}

/// 教師在指定教室建立並發布活動，回傳活動 id。
async fn new_activity(app: &Router, teacher: &str, room: &str, topic: &str, title: &str) -> String {
    let res = send(
        app,
        json_req(
            "POST",
            "/api/activities",
            Some(teacher),
            Some(json!({"title": title, "topic_ids": [topic], "classroom_id": room})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = json_body(res).await["id"].as_str().unwrap().to_string();
    let res = send(
        app,
        json_req(
            "POST",
            &format!("/api/activities/{id}/publish"),
            Some(teacher),
            None,
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    id
}

async fn start(app: &Router, cookie: &str, body: Value) -> String {
    let res = send(
        app,
        json_req("POST", "/api/conversations", Some(cookie), Some(body)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    json_body(res).await["id"].as_str().unwrap().to_string()
}

/// 直接寫入一則學生訊息與一份已完成的總結（不經過 AI），並讓對話結束。
async fn finish(pool: &PgPool, conversation: &str) {
    seed_student_message(pool, conversation, "合成訊息").await;
    let id: Uuid = conversation.parse().unwrap();
    sqlx::query(
        "INSERT INTO summaries (conversation_id, status, stance, reasons, claim, completed_at)
         VALUES ($1, 'ready', '立場', '理由', '主張', now())",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("UPDATE conversations SET status = 'ended', ended_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

async fn user_id(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// 教師 A（`a.teacher`）的 A 班有學生 `a.student` 與同學；另一位教師的 B 班有一位學生。
/// 每位學生各有一場已結束的活動對話，`a.student` 另有一場個人練習。
struct Scene {
    a: Actors,
    other_teacher: String,
    b_student: String,
    room_b: String,
    topic: String,
    act_a: String,
    act_b: String,
    conv_a: String,
    peer_conv: String,
    conv_b: String,
    practice: String,
}

async fn scene(app: &Router, pool: &PgPool) -> Scene {
    let a = seed_actors(app).await;
    let other_teacher = add_teacher(app, &a.admin, "sub-t2", "teacher2@example.com").await;
    let topic = create_topic(app, &a, "電車難題").await;
    let room_b = create_classroom(app, &other_teacher, B_ROOM_NAME).await;
    assert!(
        import_roster(app, &other_teacher, &room_b, B_EMAIL)
            .await
            .status()
            .is_success()
    );
    let b_student = login_as(app, "sub-bee", B_EMAIL).await;
    let peer = add_student(app, &a, "sub-peer", PEER_EMAIL).await;

    let act_a = new_activity(app, &a.teacher, &a.classroom, &topic, A_ACTIVITY_TITLE).await;
    let act_b = new_activity(app, &other_teacher, &room_b, &topic, B_ACTIVITY_TITLE).await;
    let conv_a = start(app, &a.student, json!({"activity_id": act_a})).await;
    let peer_conv = start(app, &peer, json!({"activity_id": act_a})).await;
    let conv_b = start(app, &b_student, json!({"activity_id": act_b})).await;
    let practice = start(app, &a.student, json!({"topic_id": topic})).await;
    for conv in [&conv_a, &peer_conv, &conv_b, &practice] {
        finish(pool, conv).await;
    }
    let s = Scene {
        a,
        other_teacher,
        b_student,
        room_b,
        topic,
        act_a,
        act_b,
        conv_a,
        peer_conv,
        conv_b,
        practice,
    };
    assert_owners_can_read(app, &s).await;
    s
}

/// 一間教室底下的教室、活動、對話與名單，用來產生端點，也用來檢查回應有沒有外露這些值。
struct Target {
    room: String,
    room_name: &'static str,
    roster_email: &'static str,
    roster_size: i64,
    act: String,
    act_title: &'static str,
    conv: String,
}

impl Target {
    /// 同一組名稱與名單，但教室、活動、對話都換成不存在的 id；用來和真正的資源比對回應。
    fn missing(&self) -> Self {
        Self {
            room: NOPE.to_string(),
            room_name: self.room_name,
            roster_email: self.roster_email,
            roster_size: self.roster_size,
            act: NOPE.to_string(),
            act_title: self.act_title,
            conv: NOPE.to_string(),
        }
    }
}

impl Scene {
    fn target_a(&self) -> Target {
        Target {
            room: self.a.classroom.clone(),
            room_name: A_ROOM_NAME,
            roster_email: PEER_EMAIL,
            roster_size: 2,
            act: self.act_a.clone(),
            act_title: A_ACTIVITY_TITLE,
            conv: self.conv_a.clone(),
        }
    }

    fn target_b(&self) -> Target {
        Target {
            room: self.room_b.clone(),
            room_name: B_ROOM_NAME,
            roster_email: B_EMAIL,
            roster_size: 1,
            act: self.act_b.clone(),
            act_title: B_ACTIVITY_TITLE,
            conv: self.conv_b.clone(),
        }
    }
}

/// 正向對照：兩班各自的教師與學生讀自己的資源都是 200。
/// 沒有這個對照，只要路由或共用守衛壞到所有請求都回 403／404，
/// 後面所有「被拒絕」「與不存在相同」的斷言仍然會成立。
async fn assert_owners_can_read(app: &Router, s: &Scene) {
    for (teacher, student, t) in [
        (&s.a.teacher, &s.a.student, s.target_a()),
        (&s.other_teacher, &s.b_student, s.target_b()),
    ] {
        for (who, cookie, path) in [
            ("教師", teacher, format!("/api/classrooms/{}", t.room)),
            (
                "教師",
                teacher,
                format!("/api/classrooms/{}/students", t.room),
            ),
            ("教師", teacher, format!("/api/activities/{}", t.act)),
            (
                "教師",
                teacher,
                format!("/api/summaries?classroom_id={}", t.room),
            ),
            (
                "教師",
                teacher,
                format!("/api/summaries/{}/messages", t.conv),
            ),
            ("學生", student, format!("/api/conversations/{}", t.conv)),
            ("學生", student, "/api/conversations".to_string()),
        ] {
            let res = send(app, get(&path, Some(cookie))).await;
            assert_eq!(
                res.status(),
                StatusCode::OK,
                "{}的{who}讀自己的資源應成功：GET {path}",
                t.room_name
            );
        }
    }
}

struct Endpoint {
    method: &'static str,
    path: String,
    body: Option<Value>,
}

fn ep(method: &'static str, path: String, body: Option<Value>) -> Endpoint {
    Endpoint { method, path, body }
}

impl Endpoint {
    /// 學生功能：開始對話與自己的對話操作（含總結、雷達、論證樹）。
    /// 其餘（教室、活動、教師讀總結原文與翻譯）都是教師功能。
    /// 只有身分與端點的角色相符，請求才會走到擁有權檢查；不相符時在角色守衛就被擋下。
    fn is_student_side(&self) -> bool {
        self.path.starts_with("/api/conversations")
    }
}

/// 教室範圍的端點。寫入請求的內容都是有效的（`room_name` 是該教室真正的名稱），
/// 權限一旦漏掉就會真的生效，例如刪除教室帶的是正確的確認名稱。
fn classroom_endpoints(room: &str, room_name: &str, roster_email: &str) -> Vec<Endpoint> {
    vec![
        ep("GET", format!("/api/classrooms/{room}"), None),
        ep(
            "PATCH",
            format!("/api/classrooms/{room}"),
            Some(json!({"description": "越權修改"})),
        ),
        ep(
            "DELETE",
            format!("/api/classrooms/{room}"),
            Some(json!({"confirm_name": room_name})),
        ),
        ep("GET", format!("/api/classrooms/{room}/students"), None),
        ep("GET", format!("/api/classrooms/{room}/roster"), None),
        ep(
            "POST",
            format!("/api/classrooms/{room}/roster/import"),
            Some(json!({"text": "越權,20000000A"})),
        ),
        ep(
            "DELETE",
            format!("/api/classrooms/{room}/roster/{roster_email}"),
            None,
        ),
        ep("GET", format!("/api/classrooms/{room}/ai-settings"), None),
        ep(
            "PUT",
            format!("/api/classrooms/{room}/ai-settings"),
            Some(json!({"provider": "openai", "model": "gpt-test"})),
        ),
        ep("GET", format!("/api/classrooms/{room}/ai-provider"), None),
        ep("GET", format!("/api/classrooms/{room}/ai-usage"), None),
        ep(
            "GET",
            format!("/api/dashboard/class?classroom_id={room}"),
            None,
        ),
        ep("GET", format!("/api/summaries?classroom_id={room}"), None),
    ]
}

/// 活動範圍的端點（含在指定教室建立活動、從活動開始對話）。
fn activity_endpoints(act: &str, topic: &str, room: &str, title: &str) -> Vec<Endpoint> {
    vec![
        ep(
            "POST",
            "/api/activities".to_string(),
            Some(json!({"title": "越權建立", "topic_ids": [topic], "classroom_id": room})),
        ),
        ep("GET", format!("/api/activities/{act}"), None),
        ep(
            "PATCH",
            format!("/api/activities/{act}"),
            Some(json!({"title": "越權修改"})),
        ),
        ep(
            "DELETE",
            format!("/api/activities/{act}"),
            Some(json!({"confirm_title": title})),
        ),
        ep("POST", format!("/api/activities/{act}/archive"), None),
        ep("POST", format!("/api/activities/{act}/unarchive"), None),
        ep("POST", format!("/api/activities/{act}/publish"), None),
        ep("POST", format!("/api/activities/{act}/close"), None),
        ep(
            "GET",
            format!("/api/activities/{act}/topics/{topic}/books"),
            None,
        ),
        ep(
            "PUT",
            format!("/api/activities/{act}/topics/{topic}/books"),
            Some(json!({"work_ids": []})),
        ),
        ep(
            "POST",
            "/api/dashboard/class/regroup".to_string(),
            Some(json!({"activity_id": act, "topic_id": topic})),
        ),
        ep(
            "POST",
            "/api/conversations".to_string(),
            Some(json!({"activity_id": act})),
        ),
    ]
}

/// 對話範圍的端點（學生自己的對話操作，以及教師的總結原文與翻譯）。
fn conversation_endpoints(conv: &str) -> Vec<Endpoint> {
    vec![
        ep("GET", format!("/api/conversations/{conv}"), None),
        ep("DELETE", format!("/api/conversations/{conv}"), None),
        ep("POST", format!("/api/conversations/{conv}/archive"), None),
        ep("POST", format!("/api/conversations/{conv}/unarchive"), None),
        ep(
            "POST",
            format!("/api/conversations/{conv}/messages"),
            Some(json!({"content": "越權發言"})),
        ),
        ep("GET", format!("/api/conversations/{conv}/stream"), None),
        ep("POST", format!("/api/conversations/{conv}/end"), None),
        ep("GET", format!("/api/conversations/{conv}/summary"), None),
        ep(
            "POST",
            format!("/api/conversations/{conv}/summary/retry"),
            None,
        ),
        ep("GET", format!("/api/conversations/{conv}/radar"), None),
        ep(
            "POST",
            format!("/api/conversations/{conv}/radar/retry"),
            None,
        ),
        ep(
            "GET",
            format!("/api/conversations/{conv}/argument-tree"),
            None,
        ),
        ep(
            "POST",
            format!("/api/conversations/{conv}/argument-tree"),
            None,
        ),
        ep("GET", format!("/api/summaries/{conv}/messages"), None),
        ep("POST", format!("/api/summaries/{conv}/translation"), None),
    ]
}

/// 一間教室的全部端點（教室、活動、對話）。
fn endpoints(t: &Target, topic: &str) -> Vec<Endpoint> {
    let mut all = classroom_endpoints(&t.room, t.room_name, t.roster_email);
    all.extend(activity_endpoints(&t.act, topic, &t.room, t.act_title));
    all.extend(conversation_endpoints(&t.conv));
    all
}

/// 真正的資源與不存在的資源各自一組端點，順序相同，可以逐一比對。
fn real_and_missing(t: &Target, topic: &str) -> Vec<(Endpoint, Endpoint)> {
    endpoints(t, topic)
        .into_iter()
        .zip(endpoints(&t.missing(), topic))
        .collect()
}

/// A 班這一側的全部端點（自己教室、自己的活動與對話）。
fn a_side(s: &Scene) -> Vec<Endpoint> {
    endpoints(&s.target_a(), &s.topic)
}

struct Reply {
    status: StatusCode,
    code: String,
    body: String,
}

async fn call(app: &Router, endpoint: &Endpoint, cookie: Option<&str>) -> Reply {
    let res = send(
        app,
        json_req(
            endpoint.method,
            &endpoint.path,
            cookie,
            endpoint.body.clone(),
        ),
    )
    .await;
    let status = res.status();
    let body = text_body(res).await;
    let code = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v["error"]["code"].as_str().map(str::to_string))
        .unwrap_or_default();
    Reply { status, code, body }
}

/// 拒絕的回應只有統一的錯誤格式，不帶目標教室的名稱、電子郵件、訊息或 id。
fn assert_clean_refusal(r: &Reply, t: &Target, what: &str) {
    assert!(
        r.status.is_client_error(),
        "{what} 應被拒絕，實際 {} {}",
        r.status,
        r.body
    );
    let v: Value = serde_json::from_str(&r.body).unwrap_or_else(|_| panic!("{what}: {}", r.body));
    let top: Vec<&String> = v.as_object().unwrap().keys().collect();
    assert_eq!(top, ["error"], "{what}: {}", r.body);
    for key in v["error"].as_object().unwrap().keys() {
        assert!(
            ["code", "message", "request_id"].contains(&key.as_str()),
            "{what} 的錯誤多了欄位 {key}: {}",
            r.body
        );
    }
    // 失敗訊息只寫是哪一類資料，不把電子郵件等值本身印出來
    for (kind, value) in [
        ("教室名稱", t.room_name),
        ("電子郵件", t.roster_email),
        ("訊息內容", "合成訊息"),
        ("教室 id", t.room.as_str()),
        ("活動 id", t.act.as_str()),
        ("對話 id", t.conv.as_str()),
    ] {
        assert!(!r.body.contains(value), "{what} 外露了目標教室的{kind}");
    }
}

/// 教室、活動、名單與對話都還在，沒有被越權請求改動；`owner` 是該教室教師的 cookie。
async fn assert_untouched(app: &Router, pool: &PgPool, owner: &str, t: &Target) {
    let res = send(
        app,
        get(&format!("/api/classrooms/{}", t.room), Some(owner)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let room = json_body(res).await;
    assert_eq!(room["name"], t.room_name);
    assert_eq!(room["is_archived"], false);
    assert!(room["description"].as_str().unwrap_or("").is_empty());

    let res = send(app, get(&format!("/api/activities/{}", t.act), Some(owner))).await;
    assert_eq!(res.status(), StatusCode::OK);
    let act = json_body(res).await;
    assert_eq!(act["title"], t.act_title);
    assert_eq!(act["status"], "published");
    assert_eq!(act["is_archived"], false);

    let (activities, roster, messages): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM activities WHERE classroom_id = $1),
                (SELECT count(*) FROM enrollments WHERE classroom_id = $1),
                (SELECT count(*) FROM messages WHERE conversation_id = $2)",
    )
    .bind(t.room.parse::<Uuid>().unwrap())
    .bind(t.conv.parse::<Uuid>().unwrap())
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!((activities, roster, messages), (1, t.roster_size, 1));
}

// ---- 未登入、名單外、停用 ----

#[sqlx::test]
async fn every_classroom_scoped_endpoint_requires_login(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = s.target_a();
    for endpoint in a_side(&s) {
        let r = call(&app, &endpoint, None).await;
        let what = format!("未登入 {} {}", endpoint.method, endpoint.path);
        assert_eq!(
            (r.status, r.code.as_str()),
            (StatusCode::UNAUTHORIZED, "unauthorized"),
            "{what}"
        );
        assert_clean_refusal(&r, &a, &what);
    }
}

#[sqlx::test]
async fn accounts_outside_every_roster_are_refused_everywhere(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = s.target_a();
    for endpoint in a_side(&s) {
        let r = call(&app, &endpoint, Some(&s.a.outsider)).await;
        let what = format!("名單外 {} {}", endpoint.method, endpoint.path);
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{what}: {}", r.body);
        // 學生功能回「尚未開通」，教師功能回「沒有權限」
        assert!(
            ["not_enrolled", "forbidden"].contains(&r.code.as_str()),
            "{what}: {}",
            r.body
        );
        assert_clean_refusal(&r, &a, &what);
    }
}

#[sqlx::test]
async fn a_disabled_account_is_refused_everywhere_even_with_a_live_session(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = s.target_a();
    // 停用時會清掉 session；這裡模擬 session 還留著，驗證每個端點自己也擋停用帳號
    for email in ["student@example.com", "teacher@example.com"] {
        sqlx::query("UPDATE users SET disabled_at = now() WHERE email = $1")
            .bind(email)
            .execute(&pool)
            .await
            .unwrap();
    }
    for (who, cookie) in [("學生", &s.a.student), ("教師", &s.a.teacher)] {
        for endpoint in a_side(&s) {
            let r = call(&app, &endpoint, Some(cookie)).await;
            let what = format!("停用的{who} {} {}", endpoint.method, endpoint.path);
            assert_eq!(
                (r.status, r.code.as_str()),
                (StatusCode::FORBIDDEN, "account_disabled"),
                "{what}"
            );
            assert_clean_refusal(&r, &a, &what);
        }
    }
    let (activities, messages): (i64, i64) =
        sqlx::query_as("SELECT (SELECT count(*) FROM activities), (SELECT count(*) FROM messages)")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        (activities, messages),
        (2, 4),
        "停用帳號的請求不能留下任何寫入"
    );
}

// ---- 別班的資源與不存在的資源無法區分 ----

#[sqlx::test]
async fn another_classrooms_resources_look_exactly_like_missing_ones(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let (a, b) = (s.target_a(), s.target_b());
    // 第三欄：這個身分走的是學生功能（Some(true)）還是教師功能（Some(false)）；名單外帳號沒有角色。
    // 與不存在的資源比對回應，只有角色相符、請求真的走到擁有權檢查時才有意義：
    // 角色不符時別班與不存在的資源在角色守衛就得到同一個 403，相等不代表什麼，
    // 這些組合只要求回應乾淨（沒有外露內容）。
    for (who, cookie, side, target) in [
        ("A 班教師", &s.a.teacher, Some(false), &b),
        ("A 班學生", &s.a.student, Some(true), &b),
        ("名單外帳號", &s.a.outsider, None, &b),
        ("B 班教師", &s.other_teacher, Some(false), &a),
        ("B 班學生", &s.b_student, Some(true), &a),
        ("名單外帳號", &s.a.outsider, None, &a),
    ] {
        for (real, missing) in real_and_missing(target, &s.topic) {
            let rr = call(&app, &real, Some(cookie)).await;
            let what = format!(
                "{who} 對 {} 的 {} {}",
                target.room_name, real.method, real.path
            );
            assert_clean_refusal(&rr, target, &what);
            if side != Some(real.is_student_side()) {
                continue;
            }
            let rn = call(&app, &missing, Some(cookie)).await;
            assert_eq!(
                (rr.status, rr.code.as_str()),
                (rn.status, rn.code.as_str()),
                "{what} 的回應與不存在的資源不同，會外露別班的資源存在"
            );
        }
    }
    assert_untouched(&app, &pool, &s.other_teacher, &b).await;
    assert_untouched(&app, &pool, &s.a.teacher, &a).await;
}

#[sqlx::test]
async fn admins_can_read_any_classroom(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    // 這些端點本來就不會輸出訊息內容或總結，只確認管理者讀得到、也沒有帶出種子訊息
    for path in [
        format!("/api/classrooms/{}", s.room_b),
        format!("/api/classrooms/{}/students", s.room_b),
        format!("/api/classrooms/{}/roster", s.room_b),
        format!("/api/classrooms/{}/ai-usage", s.room_b),
        format!("/api/dashboard/class?classroom_id={}", s.room_b),
        format!("/api/activities/{}", s.act_b),
    ] {
        let res = send(&app, get(&path, Some(&s.a.admin))).await;
        assert_eq!(res.status(), StatusCode::OK, "管理者 GET {path}");
        assert!(!text_body(res).await.contains("合成訊息"), "{path}");
    }

    // 逐字稿：每則訊息的內容都被換成 `message`（S-02.1、S-02.2）
    let path = format!("/api/summaries/{}/messages", s.conv_b);
    let res = send(&app, get(&path, Some(&s.a.admin))).await;
    assert_eq!(res.status(), StatusCode::OK, "管理者 GET {path}");
    let transcript = json_body(res).await;
    let messages = transcript["messages"].as_array().unwrap();
    assert!(!messages.is_empty(), "{path} 應有種子訊息");
    assert!(
        messages.iter().all(|m| m["content"] == "message"),
        "{path} 的訊息內容沒有被遮蔽"
    );

    // 總結：立場、理由、主張都被換成 `message`，種子文字不會出現
    let path = format!("/api/summaries?classroom_id={}", s.room_b);
    let res = send(&app, get(&path, Some(&s.a.admin))).await;
    assert_eq!(res.status(), StatusCode::OK, "管理者 GET {path}");
    let list = json_body(res).await;
    let rows = list["items"].as_array().unwrap();
    assert!(!rows.is_empty(), "{path} 應有種子總結");
    for row in rows {
        for field in ["stance", "reasons", "claim"] {
            assert_eq!(row[field], "message", "{path} 的 {field} 沒有被遮蔽");
        }
    }
}

#[sqlx::test]
async fn students_cannot_reach_a_classmates_conversation(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = s.target_a();
    for (peer, missing) in conversation_endpoints(&s.peer_conv)
        .into_iter()
        .zip(conversation_endpoints(NOPE))
    {
        let rp = call(&app, &peer, Some(&s.a.student)).await;
        let rn = call(&app, &missing, Some(&s.a.student)).await;
        let what = format!("同班同學的對話 {} {}", peer.method, peer.path);
        assert_clean_refusal(&rp, &a, &what);
        assert_eq!(
            (rp.status, rp.code.as_str()),
            (rn.status, rn.code.as_str()),
            "{what}"
        );
    }
    let messages: i64 =
        sqlx::query_scalar("SELECT count(*) FROM messages WHERE conversation_id = $1")
            .bind(s.peer_conv.parse::<Uuid>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(messages, 1);
}

#[sqlx::test]
async fn filtering_by_another_classrooms_ids_returns_nothing(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let b_student = user_id(&pool, B_EMAIL).await;
    for (cookie, what, path) in [
        (
            &s.a.teacher,
            "教師以別班活動篩選總結",
            format!("/api/summaries?activity={}", s.act_b),
        ),
        (
            &s.a.teacher,
            "教師以別班學生篩選總結",
            format!("/api/summaries?student={b_student}"),
        ),
        (
            &s.a.student,
            "學生以別班活動篩選對話",
            format!("/api/conversations?activity_id={}", s.act_b),
        ),
    ] {
        let res = send(&app, get(&path, Some(cookie))).await;
        assert_eq!(res.status(), StatusCode::OK, "{what}");
        assert_eq!(json_body(res).await["items"], json!([]), "{what}");
    }
    // 指定別人的教室與指定不存在的教室回應相同
    for room in [s.room_b.as_str(), NOPE] {
        let res = send(
            &app,
            get(
                &format!("/api/activities?classroom_id={room}"),
                Some(&s.a.teacher),
            ),
        )
        .await;
        assert_json_error(res, StatusCode::NOT_FOUND, "not_found").await;
    }
}

// ---- 教師與個人練習 ----

#[sqlx::test]
async fn teachers_never_reach_their_students_personal_practice(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = s.target_a();
    for (practice, missing) in conversation_endpoints(&s.practice)
        .into_iter()
        .zip(conversation_endpoints(NOPE))
    {
        let rp = call(&app, &practice, Some(&s.a.teacher)).await;
        let rn = call(&app, &missing, Some(&s.a.teacher)).await;
        let what = format!("教師 {} {}", practice.method, practice.path);
        assert_clean_refusal(&rp, &a, &what);
        assert_eq!(
            (rp.status, rp.code.as_str()),
            (rn.status, rn.code.as_str()),
            "{what}"
        );
    }
    // 依學生篩選總結時，也只會比對到有教室的活動對話（個人練習的 classroom_id 為空）
    let me = user_id(&pool, "student@example.com").await;
    let res = send(
        &app,
        get(&format!("/api/summaries?student={me}"), Some(&s.a.teacher)),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let ids: Vec<Value> = json_body(res).await["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["conversation_id"].clone())
        .collect();
    assert_eq!(ids, [json!(s.conv_a)]);
}

// ---- 封存的教室 ----

#[sqlx::test]
async fn an_archived_classroom_refuses_every_write(pool: PgPool) {
    let app = test_app(pool.clone());
    let s = scene(&app, &pool).await;
    let a = &s.a;
    let res = send(
        &app,
        json_req(
            "PATCH",
            &format!("/api/classrooms/{}", a.classroom),
            Some(&a.teacher),
            Some(json!({"is_archived": true})),
        ),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let room = a.classroom.as_str();
    let teacher_writes = classroom_endpoints(room, A_ROOM_NAME, PEER_EMAIL)
        .into_iter()
        .chain(activity_endpoints(
            &s.act_a,
            &s.topic,
            room,
            A_ACTIVITY_TITLE,
        ))
        .filter(|e| {
            // 刪除教室與活動不受封存限制（S-14）；從活動開始對話是學生的操作，另外驗證
            !matches!(e.method, "GET" | "DELETE") && e.path != "/api/conversations"
        })
        .chain([ep(
            "DELETE",
            format!("/api/classrooms/{room}/roster/{PEER_EMAIL}"),
            None,
        )]);
    for endpoint in teacher_writes {
        let r = call(&app, &endpoint, Some(&a.teacher)).await;
        let what = format!("封存後教師 {} {}", endpoint.method, endpoint.path);
        assert_eq!(
            (r.status, r.code.as_str()),
            (StatusCode::CONFLICT, "classroom_archived"),
            "{what}: {}",
            r.body
        );
    }
    for suffix in [
        "messages",
        "end",
        "summary/retry",
        "radar/retry",
        "argument-tree",
    ] {
        let endpoint = ep(
            "POST",
            format!("/api/conversations/{}/{suffix}", s.conv_a),
            Some(json!({"content": "封存後發言"})),
        );
        let r = call(&app, &endpoint, Some(&a.student)).await;
        assert_eq!(
            (r.status, r.code.as_str()),
            (StatusCode::CONFLICT, "classroom_archived"),
            "封存後學生 POST {suffix}: {}",
            r.body
        );
    }
    // 不能從封存教室的活動開始新對話：和活動不存在、未發布等一樣回 400（不區分原因，S-14）
    let r = call(
        &app,
        &ep(
            "POST",
            "/api/conversations".to_string(),
            Some(json!({"activity_id": s.act_a})),
        ),
        Some(&a.student),
    )
    .await;
    assert_eq!(
        (r.status, r.code.as_str()),
        (StatusCode::BAD_REQUEST, "invalid_conversation_source"),
        "{}",
        r.body
    );

    // 什麼都沒變：沒有新活動、名單照舊、活動仍是原標題與狀態、沒有新訊息與對話
    let (activities, roster, conversations, messages, title, status): (
        i64,
        i64,
        i64,
        i64,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM activities WHERE classroom_id = $1),
                (SELECT count(*) FROM enrollments WHERE classroom_id = $1),
                (SELECT count(*) FROM conversations WHERE classroom_id = $1),
                (SELECT count(*) FROM messages m JOIN conversations c ON c.id = m.conversation_id
                  WHERE c.classroom_id = $1),
                title, status
           FROM activities WHERE id = $2",
    )
    .bind(room.parse::<Uuid>().unwrap())
    .bind(s.act_a.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (
            activities,
            roster,
            conversations,
            messages,
            title.as_str(),
            status.as_str()
        ),
        (1, 2, 2, 2, "A 班活動", "published")
    );

    // 學生封存自己的對話、開始個人練習不受教室封存限制（S-14）
    for suffix in ["archive", "unarchive"] {
        let res = send(
            &app,
            json_req(
                "POST",
                &format!("/api/conversations/{}/{suffix}", s.conv_a),
                Some(&a.student),
                None,
            ),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "{suffix}");
    }
    start(&app, &a.student, json!({"topic_id": s.topic})).await;
}
