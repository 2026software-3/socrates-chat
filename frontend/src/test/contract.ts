import { Ajv2020 } from 'ajv/dist/2020.js'
import type { ErrorObject, ValidateFunction } from 'ajv'
import openapi from '../../../docs/api/openapi.json' with { type: 'json' }

type Content = Record<string, unknown>
type Operation = {
  requestBody?: { content?: Content }
  parameters?: { name: string; in: string; required?: boolean }[]
  responses?: Record<string, { content?: Content }>
}
const paths = openapi.paths as unknown as Record<string, Record<string, Operation>>

const ajv = new Ajv2020({ strict: false, validateFormats: false, allErrors: true })
ajv.addSchema(openapi, 'openapi')

const pointer = (...segments: string[]) =>
  segments.map((s) => '/' + encodeURIComponent(s.replaceAll('~', '~0').replaceAll('/', '~1'))).join('')

const normalize = (path: string) => path.replace(/:[A-Za-z_]+/g, '{}').replace(/\{[^}]+\}/g, '{}')

const specPathsByTemplate = new Map(Object.keys(paths).map((p) => [normalize(p), p]))
const specPathPatterns = Object.keys(paths)
  .filter((p) => p.includes('{'))
  .map((p) => ({ specPath: p, pattern: new RegExp('^' + p.split(/\{[^}]+\}/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('[^/]+') + '$') }))

export function findOperation(method: string, path: string) {
  const specPath =
    specPathsByTemplate.get(normalize(path)) ??
    specPathPatterns.find(({ pattern }) => pattern.test(path.replace(/:[A-Za-z_]+/g, 'x')))?.specPath
  const operation = specPath ? paths[specPath]?.[method.toLowerCase()] : undefined
  return specPath && operation ? { specPath, operation } : undefined
}

const MAINTENANCE_EXEMPT = /^\/api\/(announcements|openapi\.json|auth\/(login|logout|google\/(login|callback))|docs.*)$/

const validators = new Map<string, ValidateFunction>()
function validatorFor(ref: string) {
  let validate = validators.get(ref)
  if (!validate) {
    validate = ajv.compile({ $ref: ref })
    validators.set(ref, validate)
  }
  return validate
}

const formatErrors = (label: string, errors: ErrorObject[] | null | undefined) =>
  (errors ?? []).map((e) => `${label}：${e.instancePath || '/'} ${e.message}`)

function jsonViolations(label: string, content: Content | undefined, base: string[], body: unknown): string[] {
  const json = content?.['application/json'] as { schema?: unknown } | undefined
  if (!json) return []
  if (!json.schema) return [`${label}：契約的 JSON 內容沒有 schema`]
  const validate = validatorFor(`openapi#${pointer(...base, 'content', 'application/json', 'schema')}`)
  return validate(body) ? [] : formatErrors(label, validate.errors)
}

/** OpenAPI 的狀態碼可以是確切的 `200`、範圍 `2XX` 或 `default`。 */
function responseFor(operation: Operation, status: number) {
  const responses = operation.responses ?? {}
  const key = [String(status), `${Math.floor(status / 100)}XX`, 'default'].find((k) => k in responses)
  const response = key ? responses[key] : undefined
  return key && response ? { key, response } : undefined
}

export function contractViolations(method: string, path: string, status: number, body: unknown): string[] {
  const found = findOperation(method, path)
  if (!found) return [`契約沒有 ${method.toUpperCase()} ${path}`]
  const matched = responseFor(found.operation, status)
  if (!matched && status === 503 && !MAINTENANCE_EXEMPT.test(found.specPath)) {
    const code = (body as { error?: { code?: unknown } } | null)?.error?.code
    if (code !== 'maintenance') return [`${method.toUpperCase()} ${found.specPath} 的 503 沒有記載，且 code 不是 maintenance（是 ${String(code)}）`]
    const validate = validatorFor('openapi#/components/schemas/ErrorBody')
    return validate(body) ? [] : formatErrors('維護中的 503', validate.errors)
  }
  if (!matched) return [`契約沒有記載 ${method.toUpperCase()} ${found.specPath} 的 ${status} 回應`]
  const base = ['paths', found.specPath, method.toLowerCase(), 'responses', matched.key]
  return jsonViolations(`${method.toUpperCase()} ${found.specPath} ${matched.key}`, matched.response.content, base, body)
}

export function requestViolations(method: string, path: string, body: unknown): string[] {
  const found = findOperation(method, path)
  if (!found) return []
  const label = `${method.toUpperCase()} ${found.specPath} 的請求`
  const requestBody = found.operation.requestBody
  if (!requestBody?.content) return [`${label}：契約沒有記載 requestBody，但送出了本文`]
  return jsonViolations(label, requestBody.content, ['paths', found.specPath, method.toLowerCase(), 'requestBody'], body)
}
