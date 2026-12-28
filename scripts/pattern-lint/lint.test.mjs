import assert from 'node:assert/strict'
import { test } from 'node:test'

import { checkRepository, compare, scan } from './lint.mjs'
import { REPO_RULES, RULES } from './rules.mjs'

const RUST = 'backend/src/demo.rs'
const WORKFLOW = '.github/workflows/demo.yml'
const DOCKERFILE = 'Dockerfile'

/** 每條規則：before 是糾正前的寫法，要被擋下；after 是糾正後或不相關的寫法，要通過。 */
const CASES = {
  'user-row-lock': {
    file: RUST,
    before: [
      'sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")',
      'sqlx::query("SELECT u.id FROM classrooms c JOIN users u ON u.id = c.created_by FOR UPDATE OF u")',
      'sqlx::query("SELECT is_admin FROM users\n             WHERE email = $1\n             FOR UPDATE")',
    ],
    after: [
      'sqlx::query("SELECT id FROM users WHERE id = $1 FOR NO KEY UPDATE")',
      'sqlx::query("SELECT c.id FROM classrooms c JOIN users u ON u.id = c.created_by FOR UPDATE OF c")',
      'sqlx::query("SELECT id FROM conversations WHERE id = $1 FOR UPDATE")',
      '// SELECT id FROM users FOR UPDATE',
    ],
  },
  'nullable-user-column': {
    file: RUST,
    before: [
      'fn f() { let email: String = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").fetch_one(c); }',
      'fn f() { let rows: Vec<(Uuid, String)> = sqlx::query_as("SELECT u.id, u.email FROM users u").fetch_all(c); }',
      'fn f() { sqlx::query_as::<_, (String, bool)>("SELECT student_id, is_admin FROM users").fetch_one(c) }',
    ],
    after: [
      'fn f() { let email: Option<String> = sqlx::query_scalar("SELECT email FROM users WHERE id = $1").fetch_one(c); }',
      'fn f() { let row: Option<(Uuid, Option<String>)> = sqlx::query_as("SELECT id, email FROM users").fetch_optional(c); }',
      'fn f() { let rows: Vec<String> = sqlx::query_scalar("SELECT email FROM users WHERE is_admin AND email IS NOT NULL").fetch_all(c); }',
      'fn f() { let email: String = sqlx::query_scalar("SELECT email FROM teachers WHERE id = $1").fetch_one(c); }',
    ],
  },
  'raw-url-after-parse': {
    file: RUST,
    before: ['fn clean(raw: &str) -> Result<String, E> { let url = Url::parse(raw)?; check(&url)?; Ok(raw.to_string()) }'],
    after: [
      'fn clean(raw: &str) -> Result<String, E> { let url = Url::parse(raw)?; check(&url)?; Ok(url.into()) }',
      'fn same(a: &str, b: &str) -> bool { matches!((Url::parse(a), Url::parse(b)), (Ok(a), Ok(b)) if a == b) }',
    ],
  },
  'query-datetime': {
    file: RUST,
    before: [
      '#[derive(Deserialize, IntoParams)]\npub struct Filter { pub from: Option<DateTime<Utc>> }',
      'struct Range { to: DateTime<Utc> }\nasync fn list(Query(q): Query<Range>) {}',
      'struct Range { to: DateTime<Utc> }\nstruct List { range: Range }\nasync fn list(Query(q): Query<List>) {}',
      'fn f() { let after: Option<(DateTime<Utc>, Uuid)> = query.page.cursor("activities")?; }',
    ],
    after: [
      '#[derive(Deserialize, IntoParams)]\npub struct Filter { pub from: Option<DbTime> }',
      '#[derive(Serialize)]\npub struct Row { pub created_at: DateTime<Utc> }',
    ],
  },
  'optional-json-body': {
    file: RUST,
    before: ['async fn buy(Path(id): Path<Uuid>, body: Option<Json<Confirm>>) -> StatusCode { StatusCode::OK }'],
    after: [
      'async fn buy(Path(id): Path<Uuid>, body: Bytes) -> StatusCode { StatusCode::OK }',
      'fn f() { let rubric: Option<Json<Rubric>> = row.get(0); }',
    ],
  },
  'audit-insert': {
    file: RUST,
    before: ['sqlx::query("INSERT INTO audit_logs (actor_id, action) VALUES ($1, $2)")'],
    after: ['audit::record(&mut tx, AuditEntry::new(id, AuditAction::AdminAdded, &email)).await?;'],
  },
  'ignored-db-result': {
    file: RUST,
    before: [
      'let _ = job_store::mark_running(&state.pool, job).await;',
      'let _ = sqlx::query("UPDATE jobs SET status = $1")\n    .bind(s)\n    .execute(pool)\n    .await;',
      'let _ = audit(&mut *conn, actor, "add", &email).await;',
      'let _ = match r { Ok(()) => store::ready(p).await, Err(e) => store::fail(p, e).await };',
    ],
    after: [
      'log_db_failure(job_store::mark_running(&state.pool, job).await, "mark job running");',
      'store::fail(&state.pool, id).await?;',
      'let _ = sender.send(event).await;',
      'let _ = writeln!(out, "{line}");',
    ],
  },
  'secret-in-assert': {
    file: RUST,
    before: [
      'for secret in SECRETS { assert!(!body.contains(secret), "{secret} was sent"); }',
      'for token in tokens { assert!(!log.contains(&token), "leaked {}", token); }',
    ],
    after: [
      'for (i, secret) in SECRETS.iter().enumerate() { assert!(!body.contains(secret), "SECRETS[{i}] was sent"); }',
      'for phrase in PHRASES { assert!(!prompt.contains(phrase), "{phrase}"); }',
    ],
  },
  'alert-on-failure-only': {
    file: WORKFLOW,
    before: ["    if: always() && needs.scan.result == 'failure'", "    if: contains(needs.*.result, 'failure')"],
    after: [
      "    if: always() && needs.scan.result != 'success'",
      "    if: contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled')",
    ],
  },
  'node20-action': {
    file: WORKFLOW,
    before: ['      - uses: actions/cache@v4', `      - uses: docker/build-push-action@${'a'.repeat(40)} # v6.18.0`],
    after: [
      '      - uses: actions/cache@v6',
      `      - uses: docker/build-push-action@${'a'.repeat(40)} # v7.0.0`,
      '      - uses: Swatinem/rust-cache@v2',
      '      # - uses: actions/cache@v4',
    ],
  },
  'workflow-docker-socket': {
    file: WORKFLOW,
    before: ['          docker run --rm -v /var/run/docker.sock:/var/run/docker.sock scanner image app'],
    after: ['          docker run --rm -v "$PWD/image.tar:/image.tar:ro" scanner image --input /image.tar'],
  },
  'workflow-floating-image': {
    file: WORKFLOW,
    before: ['          docker run --rm ghcr.io/aquasecurity/trivy:latest image app'],
    after: [
      `          docker run --rm ghcr.io/aquasecurity/trivy@sha256:${'0'.repeat(64)} image app`,
      '          docker push "$REGISTRY/app:latest"',
    ],
  },
  'image-root-user': {
    file: DOCKERFILE,
    before: ['FROM debian\nCMD ["app"]', 'FROM debian\nUSER app\nUSER root', 'FROM a AS build\nUSER app\nFROM debian'],
    after: ['FROM rust AS build\nRUN cargo build\nFROM debian\nUSER 10001:10001'],
  },
  'image-copy-mode': {
    file: DOCKERFILE,
    before: ['FROM debian\nCOPY app.py /app/\nUSER app'],
    after: ['FROM debian\nCOPY --chmod=0755 app.py /app/\nCOPY --from=build /app /app\nCOPY debs/*.deb /tmp/debs/\nUSER app'],
  },
  'why-not-comment': {
    file: RUST,
    before: ['// 刻意不重試：上游會擋', 'let a = 1;\t// 故意不檢查', '/// 為什麼不用快取：資料會變'],
    after: ['// 失敗就回 502，由使用者重送', '/// 計數放在記憶體，重啟後歸零。', 'let s = "刻意不";'],
  },
}

test('every rule has cases', () => {
  assert.deepEqual(Object.keys(CASES).sort(), Object.keys(RULES).sort())
})

for (const [rule, { file, before, after }] of Object.entries(CASES)) {
  test(`${rule}: the old spelling fails and the corrected one passes`, () => {
    const rules = (source) => scan(file, source).map((hit) => hit.rule).filter((name) => name === rule)
    for (const source of before) assert.deepEqual(rules(source), [rule], source)
    for (const source of after) assert.deepEqual(rules(source), [], source)
  })
}

test('findings carry the file, the line and the trimmed text', () => {
  assert.deepEqual(scan(RUST, 'fn f() {\n    let _ = store::fail(p).await;\n}'), [
    { file: RUST, rule: 'ignored-db-result', line: 2, text: 'let _ = store::fail(p).await;' },
  ])
})

test('pattern-ok needs a reason and covers only the named rule', () => {
  const line = 'let _ = store::fail(p).await;'
  assert.equal(scan(RUST, `// pattern-ok(ignored-db-result): 呼叫端會記錄\n${line}`).length, 0)
  assert.equal(scan(RUST, `${line} // pattern-ok(ignored-db-result): 呼叫端會記錄`).length, 0)
  assert.equal(scan(RUST, `// pattern-ok(ignored-db-result):\n${line}`).length, 1)
  assert.equal(scan(RUST, `// pattern-ok(audit-insert): 呼叫端會記錄\n${line}`).length, 1)
})

test('unit tests inside backend/src are checked only for leaking secrets', () => {
  const inTests = (body) => `#[cfg(test)]\nmod tests {\n    ${body}\n}`
  assert.deepEqual(scan(RUST, inTests('let _ = store::fail(p).await;')), [])
  assert.equal(scan(RUST, inTests('assert!(!body.contains(secret), "{secret}");')).length, 1)
})

const repository = (files) => checkRepository(Object.keys(files), (file) => files[file])

test('migration-version: versions are 14 digits and unique', () => {
  const dir = 'backend/migrations'
  assert.deepEqual(repository({ [`${dir}/20260101000000_a.sql`]: '', [`${dir}/20260101000001_b.sql`]: '' }), [])
  assert.deepEqual(
    repository({ [`${dir}/20260101000000_a.sql`]: '', [`${dir}/20260101000000_b.sql`]: '', [`${dir}/2026_c.sql`]: '' }).map((hit) => hit.file),
    [`${dir}/20260101000000_b.sql`, `${dir}/2026_c.sql`],
  )
})

test('conflict-marker: leftovers are found, Markdown underlines and binary files are not', () => {
  const [ours, theirs] = ['<', '>'].map((mark) => mark.repeat(7))
  assert.deepEqual(repository({ 'a.md': `one\n${ours} HEAD\ntwo\n${theirs} main\n` }).map((hit) => [hit.rule, hit.line]), [['conflict-marker', 2]])
  assert.deepEqual(repository({ 'a.md': `Title\n${'='.repeat(7)}\n`, 'b.png': undefined }), [])
})

test('the baseline hides old findings, counts copies, and reports entries that are gone', () => {
  const hit = { file: RUST, rule: 'ignored-db-result', line: 9, text: 'let _ = store::fail(p).await;' }
  const line = `${hit.file}\t${hit.rule}\t${hit.text}`
  assert.deepEqual(compare([hit], [line]), { added: [], stale: [] })
  assert.deepEqual(compare([hit, hit], [line]), { added: [hit], stale: [] })
  assert.deepEqual(compare([], [line]), { added: [], stale: [line] })
})

test('every rule names its source and says what to write', () => {
  for (const { from, why } of [...Object.values(RULES), ...Object.values(REPO_RULES)]) {
    assert.match(from, /#\d+|Ray/)
    assert.ok(why.length > 20)
  }
})
