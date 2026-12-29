import assert from 'node:assert/strict'
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { test } from 'node:test'

import { check, scan } from './lint.mjs'

const rules = (source) => scan(source).map((f) => f.rule)

test('thread::sleep in a test is flagged', () => {
  assert.deepEqual(rules('std::thread::sleep(Duration::from_millis(5));'), ['thread-sleep'])
  assert.deepEqual(rules('thread::sleep(d);'), ['thread-sleep'])
})

test('sleeps of 100ms or more are flagged, polling-sized sleeps are not', () => {
  assert.deepEqual(rules('tokio::time::sleep(Duration::from_millis(300)).await;'), ['long-sleep'])
  assert.deepEqual(rules('sleep(std::time::Duration::from_secs(1)).await;'), ['long-sleep'])
  assert.deepEqual(rules('tokio::time::sleep(Duration::from_millis(100)).await;'), ['long-sleep'])
  assert.deepEqual(rules('tokio::time::sleep(Duration::from_millis(99)).await;'), [])
  assert.deepEqual(rules('tokio::time::sleep(Duration::from_millis(10)).await;'), [])
})

test('sleeps whose length is a variable are not flagged', () => {
  assert.deepEqual(rules('tokio::time::sleep(delay).await;'), [])
})

test('polling loops that give up within 5 seconds are flagged on the loop line', () => {
  const poll = (loop, sleep) =>
    [`    for _ in ${loop} {`, '        if done() {', '            return;', '        }', `        ${sleep}`, '    }'].join('\n')
  assert.deepEqual(scan(poll('0..200', 'tokio::time::sleep(Duration::from_millis(10)).await;')).map((f) => [f.rule, f.line]), [
    ['short-poll', 1],
  ])
  assert.deepEqual(rules(poll('0..1000', 'tokio::time::sleep(Duration::from_millis(10)).await;')), [])
  assert.deepEqual(rules(poll('0..=199', 'sleep(std::time::Duration::from_millis(25)).await;')), [])
  assert.deepEqual(rules(poll('0..3', 'send(&app).await;')), [])
})

test('elapsed() and before_acquire are flagged', () => {
  assert.deepEqual(rules('assert!(started.elapsed() < Duration::from_secs(8));'), ['elapsed'])
  assert.deepEqual(rules('.before_acquire(move |_, _| {'), ['pool-acquire-count'])
})

test('comments are ignored', () => {
  assert.deepEqual(rules('// tokio::time::sleep(Duration::from_millis(300)).await;'), [])
  assert.deepEqual(rules('    /// 數 before_acquire 的次數'), [])
})

test('flaky-ok with a reason on the same line or the line above allows it', () => {
  assert.deepEqual(
    rules('tokio::time::sleep(Duration::from_millis(300)).await; // flaky-ok: 負向檢查，變慢只會讓測試變弱'),
    [],
  )
  assert.deepEqual(
    rules(
      ['// flaky-ok: 負向檢查，變慢只會讓測試變弱', 'tokio::time::sleep(Duration::from_millis(300)).await;'].join('\n'),
    ),
    [],
  )
})

test('flaky-ok without a reason does not count', () => {
  assert.deepEqual(rules('std::thread::sleep(d); // flaky-ok'), ['thread-sleep'])
  assert.deepEqual(rules('std::thread::sleep(d); // flaky-ok:   '), ['thread-sleep'])
})

test('flaky-ok only covers the next line, not the ones after', () => {
  const source = ['// flaky-ok: 有理由', 'let a = 1;', 'std::thread::sleep(d);'].join('\n')
  assert.deepEqual(rules(source), ['thread-sleep'])
})

test('findings carry the line number and the trimmed source line', () => {
  const [finding] = scan('fn a() {}\n    std::thread::sleep(d);\n')
  assert.equal(finding.line, 2)
  assert.equal(finding.text, 'std::thread::sleep(d);')
})

function repo(files, baseline) {
  const dir = mkdtempSync(join(tmpdir(), 'flake-lint-'))
  mkdirSync(join(dir, 'backend/tests'), { recursive: true })
  for (const [name, content] of Object.entries(files)) {
    writeFileSync(join(dir, 'backend/tests', name), content)
  }
  return { dir, baseline, cleanup: () => rmSync(dir, { recursive: true, force: true }) }
}

const LONG = 'tokio::time::sleep(Duration::from_millis(300)).await;'
const entry = (file, rule, text) => `${file}\t${rule}\t${text}`

test('a violation that is not in the baseline fails', () => {
  const r = repo({ 'a.rs': LONG }, [])
  try {
    const result = check(r.dir, r.baseline)
    assert.equal(result.newFindings.length, 1)
    assert.equal(result.newFindings[0].file, 'backend/tests/a.rs')
    assert.deepEqual(result.stale, [])
  } finally {
    r.cleanup()
  }
})

test('a violation listed in the baseline passes', () => {
  const r = repo({ 'a.rs': LONG }, [entry('backend/tests/a.rs', 'long-sleep', LONG)])
  try {
    const result = check(r.dir, r.baseline)
    assert.deepEqual(result.newFindings, [])
    assert.deepEqual(result.stale, [])
  } finally {
    r.cleanup()
  }
})

test('baseline entries survive line shifts', () => {
  const r = repo({ 'a.rs': `fn x() {}\n\n${LONG}` }, [entry('backend/tests/a.rs', 'long-sleep', LONG)])
  try {
    assert.deepEqual(check(r.dir, r.baseline).newFindings, [])
  } finally {
    r.cleanup()
  }
})

test('a second copy of a baselined line is a new violation', () => {
  const r = repo({ 'a.rs': `${LONG}\n${LONG}` }, [entry('backend/tests/a.rs', 'long-sleep', LONG)])
  try {
    assert.equal(check(r.dir, r.baseline).newFindings.length, 1)
  } finally {
    r.cleanup()
  }
})

test('a baseline entry whose violation is gone is reported as stale', () => {
  const r = repo({ 'a.rs': 'fn ok() {}' }, [entry('backend/tests/a.rs', 'long-sleep', LONG)])
  try {
    const result = check(r.dir, r.baseline)
    assert.deepEqual(result.newFindings, [])
    assert.equal(result.stale.length, 1)
  } finally {
    r.cleanup()
  }
})

test('nested directories under backend/tests are scanned', () => {
  const r = repo({}, [])
  try {
    mkdirSync(join(r.dir, 'backend/tests/common'))
    writeFileSync(join(r.dir, 'backend/tests/common/mod.rs'), LONG)
    assert.equal(check(r.dir, r.baseline).newFindings[0].file, 'backend/tests/common/mod.rs')
  } finally {
    r.cleanup()
  }
})

test('timeouts under one second are flagged as short-timeout', () => {
  assert.deepEqual(rules('const SHORT: Duration = Duration::from_millis(300);'), ['short-timeout'])
  assert.deepEqual(rules('let r = timeout(Duration::from_millis(50), fut).await;'), ['short-timeout'])
  assert.deepEqual(rules('client.timeout(std::time::Duration::from_micros(500))'), ['short-timeout'])
  assert.deepEqual(rules('let deadline = Duration::from_nanos(10);'), ['short-timeout'])
  assert.deepEqual(rules('request_timeout: Duration::from_secs_f64(0.5),'), ['short-timeout'])
})

test('a short Duration on its own line as the argument of a multi-line timeout( call is flagged', () => {
  assert.deepEqual(
    rules(['let _ = tokio::time::timeout(', '    std::time::Duration::from_millis(10),', '    fut,', ').await;'].join('\n')),
    ['short-timeout'],
  )
})

test('fake-service delays, cooldowns and measured values are not short-timeout', () => {
  assert.deepEqual(rules('let pace = Duration::from_millis(300);'), [])
  assert.deepEqual(rules('let ai = FakeAi::with(vec![Paced(vec![GOOD], Duration::from_millis(400))]);'), [])
  assert.deepEqual(rules('.with_default_cooldown(std::time::Duration::from_millis(10)),'), [])
  assert.deepEqual(rules('m.record_http_request("GET", "/x", 200, Duration::from_millis(42), None);'), [])
})

test('timeouts of one second or more are not short-timeout', () => {
  assert.deepEqual(rules('const STEP: Duration = Duration::from_millis(1_000);'), [])
  assert.deepEqual(rules('const STEP: Duration = Duration::from_secs(10);'), [])
  assert.deepEqual(rules('request_timeout: Duration::from_secs_f64(1.5),'), [])
})

test('sleeps and polling intervals are left to the sleep rules, not short-timeout', () => {
  assert.deepEqual(rules('tokio::time::sleep(Duration::from_millis(10)).await;'), [])
  assert.deepEqual(rules('let mut tick = tokio::time::interval(Duration::from_millis(20));'), [])
})

test('flaky-ok with a reason allows a short timeout', () => {
  assert.deepEqual(
    rules(['// flaky-ok: 只用在預期逾時的假服務，變慢只會更早逾時', 'const HANG: Duration = Duration::from_millis(300);'].join('\n')),
    [],
  )
})

function srcRepo(files) {
  const dir = mkdtempSync(join(tmpdir(), 'flake-lint-src-'))
  for (const [name, content] of Object.entries(files)) {
    mkdirSync(join(dir, name, '..'), { recursive: true })
    writeFileSync(join(dir, name), content)
  }
  return { dir, cleanup: () => rmSync(dir, { recursive: true, force: true }) }
}

const SHORT_LINE = 'const SHORT: Duration = Duration::from_millis(300);'

test('a test module file declared with #[cfg(test)] mod under backend/src is scanned', () => {
  const r = srcRepo({
    'backend/src/ai_providers.rs': 'pub fn real() {}\n#[cfg(test)]\nmod tests;\n',
    'backend/src/ai_providers/tests.rs': `use super::*;\n${SHORT_LINE}\n`,
  })
  try {
    const result = check(r.dir, [])
    assert.deepEqual(
      result.newFindings.map((f) => [f.file, f.rule, f.line]),
      [['backend/src/ai_providers/tests.rs', 'short-timeout', 2]],
    )
  } finally {
    r.cleanup()
  }
})

test('mod.rs and lib.rs resolve their test module files', () => {
  const r = srcRepo({
    'backend/src/lib.rs': '#[cfg(test)] mod tests;\n',
    'backend/src/tests.rs': SHORT_LINE,
    'backend/src/net/mod.rs': '#[cfg(test)]\nmod checks;\n',
    'backend/src/net/checks/mod.rs': SHORT_LINE,
  })
  try {
    assert.deepEqual(
      check(r.dir, []).newFindings.map((f) => f.file).sort(),
      ['backend/src/net/checks/mod.rs', 'backend/src/tests.rs'],
    )
  } finally {
    r.cleanup()
  }
})

test('only the inline #[cfg(test)] module of a production file is scanned', () => {
  const source = [
    'pub const PROD_TIMEOUT: Duration = Duration::from_millis(300);',
    'fn real() { let s = "{"; }',
    '#[cfg(test)]',
    'mod tests {',
    '    use super::*;',
    '    fn helper() { if true { } }',
    `    ${SHORT_LINE}`,
    '}',
    'pub fn after() { std::thread::sleep(d); }',
  ].join('\n')
  const r = srcRepo({ 'backend/src/thing.rs': source })
  try {
    assert.deepEqual(
      check(r.dir, []).newFindings.map((f) => [f.rule, f.line]),
      [['short-timeout', 7]],
    )
  } finally {
    r.cleanup()
  }
})

test('production files without test modules under backend/src are not scanned', () => {
  const r = srcRepo({ 'backend/src/config.rs': `${SHORT_LINE}\nstd::thread::sleep(d);\n` })
  try {
    assert.deepEqual(check(r.dir, []).newFindings, [])
  } finally {
    r.cleanup()
  }
})
