import { functions, matching, splitTopLevel, tokenize } from './rust.mjs'

const isBackendSource = (file) => /^backend\/src\/.*\.rs$/.test(file)
const isBackendRust = (file) => /^backend\/(?:src|tests|fuzz)\/.*\.rs$/.test(file)
const isWorkflow = (file) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(file)
const isDockerfile = (file) => /(?:^|[/.])Dockerfile$/.test(file)
const isCompose = (file) => /(?:^|[/.-])compose[^/]*\.ya?ml$|^deploy\/.*compose\/.*\.ya?ml$/.test(file)
const isEnv = (file) => /\.env(?:\.example)?$/.test(file)
const isCode = (file) =>
  (/\.(?:rs|tsx?|m?js|css|sh|py|ya?ml|conf)$/.test(file) || isDockerfile(file)) && !/^(?:docs|prototypes)\//.test(file)

/** users 裡可以是 NULL 的 column（backend/migrations 的 users 資料表）。 */
const NULLABLE_USER_COLUMNS = ['email', 'google_sub', 'student_id', 'imported_name', 'password_hash', 'display_name', 'disabled_at']

/** Node.js 20 已從 GitHub Actions 移除，這些 action 要用改跑 Node.js 24 的主版號。 */
const NODE24_ACTIONS = {
  'actions/cache': 6,
  'actions/upload-artifact': 7,
  'actions/download-artifact': 8,
  'docker/setup-buildx-action': 4,
  'docker/login-action': 4,
  'docker/build-push-action': 7,
}

/** 同時打開頁面的學生人數，與登入前每人送出的請求數（backend/tests/g7/api_rate_limit.rs 用同樣的數字驗預設值）。 */
const RATE_LIMIT_FLOORS = { LOGIN_RATE_BURST: 60, API_RATE_IP_BURST: 120 * 8 }

/** 不測或限定身分的端點清單。nonJson 的清單只能放回應不是 JSON 的 GET。 */
const ENDPOINT_LISTS = [
  { file: 'backend/fuzz/fuzz_targets/http_json_body.rs', names: ['EXCLUDED'] },
  { file: 'backend/tests/g7/authz_matrix.rs', names: ['SHARED_PREFIXES'], prefix: true },
  { file: 'backend/tests/g7/authz_matrix.rs', names: ['NOT_CRAWLED'], nonJson: true },
  { file: 'scripts/security-scan/prepare.py', names: ['EXCLUDED', 'STUDENT_ONLY', 'TEACHER_ONLY', 'ADMIN_ONLY'] },
  { file: 'frontend/tests/fullstack/contract.spec.ts', names: ['SKIPPED'], nonJson: true },
]

function* lines(source) {
  let index = 0
  for (const text of source.split('\n')) {
    yield { index, text }
    index += text.length + 1
  }
}

function* matches(source, pattern) {
  for (const m of source.matchAll(pattern)) yield m.index
}

/** 環境變數檔與 compose 裡某個變數的字面值；`# KEY=value` 這種範例也算。 */
function* settings(source, key) {
  for (const { index, text } of lines(source)) {
    const value = new RegExp(`^\\s*(?:#\\s*)?(?:-\\s+)?${key}(?:=|:\\s+)["']?([^\\s"'#]+)`).exec(text)?.[1]
    if (value && !value.startsWith('$')) yield { index, value }
  }
}

function cidr(text) {
  const [, a, b, c, d, bits] = /^(\d+)\.(\d+)\.(\d+)\.(\d+)\/(\d+)$/.exec(text) ?? []
  return bits === undefined ? undefined : { address: ((+a << 24) | (+b << 16) | (+c << 8) | +d) >>> 0, bits: +bits }
}

/** outer 網段是否涵蓋整個 inner 網段。 */
function covers(outer, inner) {
  const size = 2 ** (32 - outer.bits)
  return outer.bits <= inner.bits && Math.floor(outer.address / size) === Math.floor(inner.address / size)
}

/** YAML 與 Dockerfile 的整行註解換成空白，位置不變。 */
const withoutComments = (source) => source.replace(/^\s*#.*$/gm, (line) => ' '.repeat(line.length))

export const RULES = {
  'user-row-lock': {
    from: '#1123',
    why: '鎖 users 用 `FOR NO KEY UPDATE`。`FOR UPDATE` 會擋住其他交易寫稽核、點數時的外鍵檢查（KEY SHARE），兩邊互等就死鎖。只有接著刪除帳號，或改 email、google_sub、student_id 這些唯一鍵時才需要 `FOR UPDATE`。',
    applies: isBackendSource,
    *check(source) {
      for (const { start, text } of tokenize(source).strings) {
        const users = /\b(?:FROM|JOIN)\s+users\b(?:\s+(?:AS\s+)?(?!WHERE\b|ORDER\b|FOR\b|JOIN\b|ON\b|LEFT\b|LIMIT\b)(\w+))?/i.exec(text)
        const lock = /\bFOR\s+UPDATE\b(?:\s+OF\s+([\w\s,]+))?/i.exec(text)
        if (!users || !lock) continue
        const locked = lock[1]?.split(',').map((name) => name.trim().split(/\s/)[0])
        if (!locked || locked.includes(users[1] ?? 'users')) yield start
      }
    },
  },

  'nullable-user-column': {
    from: '#1087',
    why: '這個 users 的 column 可以是 NULL（例如沒有電子郵件的學生），用 `Option<_>` 接；直接解碼成 `String` 遇到 NULL 會回 500。',
    applies: isBackendSource,
    *check(source) {
      const { code, strings } = tokenize(source)
      for (const m of code.matchAll(/\bquery_(?:as|scalar)(?:::<\s*_\s*,\s*([^;]*?)>)?\s*\(/g)) {
        const open = m.index + m[0].length - 1
        const sql = strings.find((s) => s.start > open && s.start < matching(code, open))
        const select = /^\s*SELECT\s+([\s\S]+?)\s+FROM\s+users\b([\s\S]*)$/i.exec(sql?.text ?? '')
        if (!select) continue
        const statement = code.slice(Math.max(code.lastIndexOf(';', m.index), code.lastIndexOf('{', m.index)) + 1, m.index)
        let type = m[1] ?? /\blet\s+[^:=]+:\s*([^=]+)=/.exec(statement)?.[1]
        if (!type) continue
        type = type.trim()
        for (const wrapper = /^(?:Option|Vec)<([\s\S]*)>$/; wrapper.test(type) && !/^Option<\s*[\w:]+\s*>$/.test(type); ) {
          type = wrapper.exec(type)[1].trim()
        }
        const types = type.startsWith('(') ? splitTopLevel(type.slice(1, -1)) : [type]
        const columns = splitTopLevel(select[1]).map((column) => column.replace(/^\w+\./, ''))
        const unsafe = columns.some(
          (column, i) =>
            NULLABLE_USER_COLUMNS.includes(column) &&
            /^(?:String|DateTime<\w+>)$/.test(types[i] ?? '') &&
            !new RegExp(`\\b${column}\\s+IS\\s+NOT\\s+NULL\\b`, 'i').test(select[2]),
        )
        if (unsafe) yield m.index
      }
    },
  },

  'raw-url-after-parse': {
    from: '#1230',
    why: '檢查過的是解析後的網址，存的也要是它：回傳 `parsed.into()`。`Url::parse` 接受 `WS://`、`ws:host` 這類寫法，存原字串會被資料庫的 CHECK 拒絕而回 500。',
    applies: isBackendSource,
    *check(source) {
      const { code } = tokenize(source)
      for (const { body } of functions(code)) {
        const text = code.slice(...body)
        for (const parsed of text.matchAll(/\bUrl::parse\(\s*&?(\w+)\s*\)/g)) {
          const raw = new RegExp(`\\bOk\\(\\s*${parsed[1]}\\.(?:to_string|to_owned|into|clone)\\(\\)\\s*\\)`).exec(text)
          if (raw) yield body[0] + raw.index
        }
      }
    },
  },

  'query-datetime': {
    from: '#1098',
    why: '查詢參數與分頁游標的時間用 `pagination::DbTime`。`DateTime<_>` 收得下 PostgreSQL 存不了的年份，查詢時會回 500；`DbTime` 在解析時就回 400。',
    applies: isBackendSource,
    *check(source) {
      const { code } = tokenize(source)
      for (const m of code.matchAll(/:\s*Option<([^=;]*)>\s*=\s*[\w.]+\.cursor\(/g)) if (/\bDateTime</.test(m[1])) yield m.index
      const structs = new Map()
      for (const m of code.matchAll(/((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?struct\s+(\w+)\s*\{/g)) {
        const open = m.index + m[0].length - 1
        structs.set(m[2], { open, params: /\bIntoParams\b/.test(m[1]), fields: code.slice(open, matching(code, open)) })
      }
      const parsed = new Set([...code.matchAll(/\b(?:Query|cursor::)<\s*(\w+)\s*>/g)].map((m) => m[1]))
      for (const [name, { params }] of structs) if (params) parsed.add(name)
      for (const name of parsed) {
        const { open, fields } = structs.get(name) ?? { fields: '' }
        for (const [type] of fields.matchAll(/\b[A-Z]\w*/g)) if (structs.has(type)) parsed.add(type)
        for (const at of matches(fields, /\bDateTime</g)) yield open + at
      }
    },
  },

  'optional-json-body': {
    from: '#1090',
    why: '不要用 `Option<Json<_>>` 接請求內容：缺少 Content-Type 時它會直接略過本文，使用者送的條件就不見了。收 `Bytes`，只有空的本文才當成沒送（見 purchase.rs 的 `confirmed_price`）。',
    applies: isBackendSource,
    *check(source) {
      const { code } = tokenize(source)
      for (const { params } of functions(code)) {
        for (const at of matches(code.slice(...params), /:\s*Option<\s*(?:axum::)?Json</g)) yield params[0] + at
      }
    },
  },

  'audit-insert': {
    from: '#1156',
    why: '稽核只透過 `audit::record(&mut tx, AuditEntry::new(..))` 寫入：動作有型別、和變更在同一個交易。各自寫 INSERT 時，動作代碼漏加進約束也不會有人發現。',
    applies: (file) => isBackendSource(file) && file !== 'backend/src/audit.rs',
    *check(source) {
      for (const { start, text } of tokenize(source).strings) if (/\bINSERT\s+INTO\s+audit_logs\b/i.test(text)) yield start
    },
  },

  'ignored-db-result': {
    from: '#1156、#1236',
    why: '不要用 `let _ =` 丟掉資料庫寫入的結果，寫入失敗會完全沒有紀錄。能中止就用 `?`；已經在收尾、無法改變結果時用 `error::log_db_failure`。',
    applies: isBackendSource,
    *check(source) {
      const { code } = tokenize(source)
      for (const m of code.matchAll(/\blet\s+_\s*=\s*/g)) {
        let end = m.index + m[0].length
        while (end < code.length && code[end] !== ';') end = '([{'.includes(code[end]) ? matching(code, end) + 1 : end + 1
        const value = code.slice(m.index, end)
        if (/\.await\b(?!\s*\??\s*\.unwrap)/.test(value) && !/\.await\s*\?\s*$/.test(value) && /\bsqlx::query|\w*store::\w+\(|\baudit(?:::record|_\w+)?\(/.test(value)) yield m.index
      }
    },
  },

  'secret-in-assert': {
    from: '#1007、#1129',
    why: '檢查「不含敏感內容」的斷言失敗時，不要把那段內容印進測試日誌。改印它在清單裡的索引，例如 `"SECRETS[{i}] was sent"`。',
    applies: isBackendRust,
    *check(source) {
      const { code, strings } = tokenize(source)
      for (const m of code.matchAll(/\bassert!\(\s*!/g)) {
        const open = m.index + 'assert!'.length
        const close = matching(code, open)
        const needle = /\.contains\(\s*[&*]*(\w*(?:secret|password|token|credential)\w*)\b/i.exec(code.slice(open, close))?.[1]
        if (!needle) continue
        const inline = new RegExp(`\\{${needle}(?::[^}]*)?\\}`)
        const message = strings.find((s) => s.start > open && s.start < close && inline.test(s.text))
        const argument = new RegExp(`",[^"]*\\b${needle}\\b`).test(code.slice(open, close))
        if (message || argument) yield m.index
      }
    },
  },

  'alert-on-failure-only': {
    from: '#1129',
    why: '逾時的 job 結果是 `cancelled`，只比對 `failure` 就不會通報。改用 `needs.<job>.result != \'success\'`，或同時檢查 `cancelled`。',
    applies: isWorkflow,
    *check(source) {
      for (const { index, text } of lines(withoutComments(source))) {
        const failure = /needs\.[\w*-]+\.result\s*==\s*'failure'|contains\(\s*needs\.\*\.result\s*,\s*'failure'\s*\)/.exec(text)
        if (failure && !/'cancelled'/.test(text)) yield index + failure.index
      }
    },
  },

  'node20-action': {
    from: '#1226',
    why: `這個版本的 action 還在用已移除的 Node.js 20。最低主版號：${Object.entries(NODE24_ACTIONS).map(([name, major]) => `${name} v${major}`).join('、')}。`,
    applies: isWorkflow,
    *check(source) {
      for (const { index, text } of lines(withoutComments(source))) {
        const uses = /\buses:\s*([\w.-]+\/[\w.-]+)(?:\/[\w./-]+)?@(\S+)(?:\s*#\s*(\S+))?/.exec(text)
        const minimum = NODE24_ACTIONS[uses?.[1]]
        if (!minimum) continue
        const version = /^v(\d+)/.exec(uses[2]) ?? /^v(\d+)/.exec(uses[3] ?? '')
        if (!version || Number(version[1]) < minimum) yield index + uses.index
      }
    },
  },

  'workflow-docker-socket': {
    from: '#1127',
    why: '不要把 Docker socket 掛給 CI 裡的容器，它就能改掉要發布的映像。先 `docker save` 成 tar，再唯讀掛給掃描器。',
    applies: isWorkflow,
    *check(source) {
      yield* matches(withoutComments(source), /(?:-v|--volume|--mount)[\s=]\S*docker\.sock/g)
    },
  },

  'workflow-floating-image': {
    from: '#1127',
    why: 'CI 執行的外部映像要釘 digest（`name@sha256:...`）；`:latest` 換了內容就會用這個 job 的權限執行。',
    applies: isWorkflow,
    *check(source) {
      yield* matches(withoutComments(source), /(?<![\w$}/.-])[a-z0-9.-]+(?:\/[a-z0-9._-]+)+:latest\b/g)
    },
  },

  'image-root-user': {
    from: '#1066',
    why: '最終映像要用 `USER` 換成非 root 使用者，且之後不能換回 root。',
    applies: isDockerfile,
    *check(source) {
      const { from, user } = finalStage(source)
      if (from !== undefined && (!user || /^(?:root|0)(?::|$)/.test(user))) yield from
    },
  },

  'image-copy-mode': {
    from: '#1066',
    why: '以非 root 執行的映像，複製進去的檔案要用 `COPY --chmod=` 寫明權限；沿用來源檔的話，建置主機的 umask 可能讓程式讀不到檔案。',
    applies: isDockerfile,
    *check(source) {
      const { copies, user } = finalStage(source)
      if (user) for (const { index, text } of copies) if (!/--(?:from|chmod)=|\s\/tmp\//.test(text)) yield index
    },
  },

  'healthcheck-command': {
    from: '#1269',
    why: '健康檢查只能用映像裡有的程式：後端映像是 distroless，沒有 shell，用 `["CMD", "/usr/local/bin/socrates-chat-backend", "healthcheck"]`；其他映像沒有 curl 與 wget，用映像內建的 python 或 bash。',
    applies: (file) => isCompose(file) || isDockerfile(file),
    *check(source, file) {
      const text = withoutComments(source)
      const pattern = isDockerfile(file) ? /^HEALTHCHECK\b(?:[^\n]*\\\n)*[^\n]*/gm : /^( +)test:(?:[^\n]*(?:\n\1 +[^\n]*)*)/gm
      for (const m of text.matchAll(pattern)) {
        const service = [...text.slice(0, m.index).matchAll(/^ {2}([\w-]+):\s*$/gm)].at(-1)?.[1] ?? ''
        const backend = isDockerfile(file) ? file === 'Dockerfile' : /^(?:[\w-]+-)?app$/.test(service)
        if (/\b(?:curl|wget)\b/.test(m[0]) || (backend && !/"\/usr\/local\/bin\/socrates-chat-backend",\s*"healthcheck"/.test(m[0]))) yield m.index + (m[1]?.length ?? 0)
      }
    },
  },

  'public-bind': {
    from: '#1269',
    why: '服務預設只綁本機：compose 的 `ports` 寫明主機位址（`127.0.0.1:3000:3000` 或 tailnet 位址變數），`scripts/` 的服務預設 `127.0.0.1`。語音辨識這類服務沒有身分驗證，綁在所有介面上等於對外公開。',
    applies: (file) => isCompose(file) || /^scripts\/.*\.py$/.test(file),
    *check(source, file) {
      if (!isCompose(file)) return yield* matches(source, /\bget\(\s*["']\w*HOST["']\s*,\s*["']0\.0\.0\.0["']/g)
      for (const m of withoutComments(source).matchAll(/^( +)ports:\s*\n((?:\1 *- [^\n]*\n?)+)/gm)) {
        const start = m.index + m[0].length - m[2].length
        for (const { index, text } of lines(m[2])) {
          const entry = /-\s+["']?([^"'\s]+)/.exec(text)?.[1]
          if (!entry) continue
          const parts = entry.replace(/\$\{[^}]*\}/g, 'x').split(':')
          const address = /^\$\{(\w+)/.exec(entry)?.[1]
          const hasAddress = parts.length === 3 || (parts.length === 2 && /(?:IP|BIND|ADDR)$/.test(address ?? ''))
          if (!hasAddress || entry.startsWith('0.0.0.0:')) yield start + index
        }
      }
    },
  },

  'rate-limit-floor': {
    from: '#1269',
    why: `校園 NAT 後整班共用一個 IP，上限太低會讓整班被擋。最低值：${Object.entries(RATE_LIMIT_FLOORS).map(([name, floor]) => `${name}=${floor}`).join('、')}。`,
    applies: (file) => isEnv(file) || isCompose(file),
    *check(source) {
      for (const [name, floor] of Object.entries(RATE_LIMIT_FLOORS)) {
        for (const { index, value } of settings(source, name)) if (Number(value) < floor) yield index
      }
    },
  },

  'speech-key-host': {
    from: '#1269',
    why: '後端會把 OpenAI 的 API key 送到 `OPENAI_STT_BASE_URL`。只能指向 compose 服務、本機、私有網段或 `https://api.openai.com`。',
    applies: (file) => isEnv(file) || isCompose(file),
    *check(source) {
      const trusted = /^https?:\/\/(?:[\w-]+|127(?:\.\d+){3}|10(?:\.\d+){3}|192\.168(?:\.\d+){2}|172\.(?:1[6-9]|2\d|3[01])(?:\.\d+){2}|host\.docker\.internal|[\w.-]+\.ts\.net)(?::\d+)?(?:\/|$)|^https:\/\/api\.openai\.com(?:\/|$)/
      for (const { index, value } of settings(source, 'OPENAI_STT_BASE_URL')) if (!trusted.test(value)) yield index
    },
  },

  'why-not-comment': {
    from: '#1269',
    why: '註解寫程式做什麼，以及這樣做的理由；「刻意不做某事的原因」寫在 PR 說明或 docs/specs/decisions.md。',
    applies: isCode,
    *check(source) {
for (const { index, text } of lines(source)) {
        const comment = text.search(/^\s*(?:\/\/|#|\*|\/\*)|\s(?:\/\/|#)\s/)
        const phrase = comment === -1 ? -1 : text.slice(comment).search(/(?:刻意|故意)不|為(?:什麼|何)不|之所以不/)
        if (phrase !== -1) yield index + comment + phrase
      }
    },
  },
}

/** Dockerfile 最後一個 stage 的 FROM 位置、最後的 USER，以及 COPY 指令。 */
function finalStage(source) {
  let stage = { from: undefined, user: undefined, copies: [] }
  for (const { index, text } of lines(withoutComments(source))) {
    const [, instruction, rest] = /^\s*(FROM|USER|COPY)\s+(.*)$/i.exec(text) ?? []
    if (/^FROM$/i.test(instruction)) stage = { from: index, user: undefined, copies: [] }
    if (/^USER$/i.test(instruction)) stage.user = rest.trim()
    if (/^COPY$/i.test(instruction)) stage.copies.push({ index, text })
  }
  return stage
}

/** 要看整個 repo 才判斷得出來的規則；files 是全部路徑，read 讀出文字內容。 */
export const REPO_RULES = {
  'proxy-subnet': {
    from: '#1085、#1269',
    why: '`TRUSTED_PROXIES` 要涵蓋 compose 的每個固定網段，否則所有請求的來源 IP 都會變成代理，登入限流會把所有人當成同一個人。',
    *check(files, read) {
      const compose = files.filter(isCompose)
      const subnets = compose.flatMap((file) => [...settings(read(file) ?? '', 'subnet')].map(({ value }) => cidr(value)).filter(Boolean))
      for (const file of [...compose, ...files.filter(isEnv)]) {
        const source = read(file) ?? ''
        for (const { index, value } of settings(source, 'TRUSTED_PROXIES')) {
          const trusted = value.split(',').map(cidr).filter(Boolean)
          if (subnets.every((subnet) => trusted.some((outer) => covers(outer, subnet)))) continue
          yield { file, line: source.slice(0, index).split('\n').length, text: `TRUSTED_PROXIES=${value}` }
        }
      }
    },
  },

  'endpoint-list': {
    from: '#1269',
    why: '測試與掃描的端點清單要和 `docs/api/openapi.json` 一致：端點要存在；因為「不是 JSON 回應」而略過的 GET，文件裡就不能有 JSON 的成功回應。',
    *check(files, read) {
      const document = files.includes('docs/api/openapi.json') ? JSON.parse(read('docs/api/openapi.json')).paths : undefined
      if (!document) return
      const paths = Object.keys(document)
      const returnsJson = (path) =>
        Object.entries(document[path]?.get?.responses ?? {}).some(([status, { content }]) => status.startsWith('2') && content?.['application/json'])
      for (const { file, names, prefix, nonJson } of ENDPOINT_LISTS.filter((list) => files.includes(list.file))) {
        const source = withoutComments(read(file))
        for (const name of names) {
          const list = new RegExp(`^(?:const )?${name}\\b[^=]*= *(?=[/[{])`, 'm').exec(source)
          const open = (list?.index ?? 0) + (list?.[0].length ?? 0)
          const at = (index, text) => ({ file, line: source.slice(0, index).split('\n').length, text })
          if (!list) yield { file, line: 1, text: `找不到清單 ${name}` }
          else if (source[open] === '/') {
            const skipped = new RegExp(source.slice(open + 1, source.lastIndexOf('/', source.indexOf('\n', open))))
            for (const path of paths) if (skipped.test(path) && returnsJson(path)) yield at(open, `${name}: ${path}`)
          } else {
            for (const m of source.slice(open, matching(source, open)).matchAll(/["']([^"'\n]+)["']/g)) {
              const [path, method = '*'] = m[1].split(' ').reverse()
              const exists = prefix ? paths.some((p) => p.startsWith(path)) : document[path] && (method === '*' || document[path][method.toLowerCase()])
              if (!exists || (nonJson && returnsJson(path))) yield at(open + m.index, `${name}: ${m[1]}`)
            }
          }
        }
      }
    },
  },

  'migration-version': {
    from: '#902、#1094',
    why: 'migration 檔名要是 `YYYYMMDDHHMMSS_說明.sql`，而且版本號不能和別的檔案相同，否則 sqlx 會回報 VersionMismatch。還沒合併的那一個改用新的版本號。',
    *check(files) {
      const versions = new Map()
      for (const file of files.filter((f) => /^backend\/migrations\/[^/]+\.sql$/.test(f)).sort()) {
        const version = /^(\d{14})_[a-z0-9_]+\.sql$/.exec(file.split('/').pop())?.[1]
        if (!version || versions.has(version)) yield { file, line: 1, text: versions.has(version) ? `與 ${versions.get(version)} 相同` : file }
        else versions.set(version, file)
      }
    },
  },

  'conflict-marker': {
    from: '#1209',
    why: '合併衝突的標記還留在檔案裡，解完衝突再 commit。',
    *check(files, read) {
      for (const file of files) {
        const source = read(file)
        if (source === undefined) continue
        const at = source.search(/^(?:<{7}|\|{7}|>{7})(?: |$)/m)
        if (at !== -1) yield { file, line: source.slice(0, at).split('\n').length, text: source.slice(at).split('\n', 1)[0] }
      }
    },
  },
}
