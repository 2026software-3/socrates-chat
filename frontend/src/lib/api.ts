export class ApiError extends Error {
  readonly status: number
  readonly code: string
  readonly requestId: string
  readonly target?: string
  readonly traceparent?: string

  constructor(status: number, code: string, requestId: string, target?: string, traceparent?: string) {
    super(code)
    this.name = 'ApiError'
    this.status = status
    this.code = code
    this.requestId = requestId
    this.target = target
    this.traceparent = traceparent
  }
}

import { markAiUsageStale } from '@/lib/ai-usage-events'

/** 登出、以及登入後讀取帳號最多等這麼久，再久就當作連不上，讓人可以重試 */
export const ANSWER_LIMIT_MS = 15_000

type Method = 'GET' | 'POST' | 'PATCH' | 'PUT' | 'DELETE'

async function request<T>(method: Method, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  try {
    return await send<T>(method, path, body, signal)
  } finally {
    if (method !== 'GET') markAiUsageStale()
  }
}

// Keep the response body and HTTP status available to stream, audio and probe callers.
async function requestResponse(path: string, init?: RequestInit): Promise<Response> {
  try {
    return await fetch(path, { ...init, credentials: 'same-origin' })
  } catch (error) {
    if (init?.signal?.aborted || isAbortError(error)) throw error
    throw new ApiError(0, 'network', '')
  }
}

async function send<T>(method: Method, path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
  const res = await requestResponse(path, {
    method,
    headers: {
      Accept: 'application/json',
      ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
    },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal,
  })
  if (res.ok) {
    if (res.status === 204) return undefined as T
    const text = await res.text()
    return (text ? JSON.parse(text) : undefined) as T
  }
  throw await apiErrorFrom(res)
}

export async function apiErrorFrom(res: Response): Promise<ApiError> {
  let code = 'internal'
  let requestId = res.headers.get('x-request-id') ?? ''
  const traceparent = res.headers.get('traceparent') ?? undefined
  let target: string | undefined
  try {
    const data = await res.json()
    code = data?.error?.code ?? code
    requestId = data?.error?.request_id ?? requestId
    target = typeof data?.error?.target === 'string' ? data.error.target : undefined
  } catch {
    // 非 JSON 錯誤（例如反向代理的 502）
  }
  return new ApiError(res.status, code, requestId, target, traceparent)
}

async function getText(path: string, signal?: AbortSignal): Promise<string> {
  const res = await requestResponse(path, {
    method: 'GET',
    headers: { Accept: 'text/plain, application/json' },
    signal,
  })
  if (res.ok) return await res.text()
  throw await apiErrorFrom(res)
}

export const api = {
  requestResponse,
  get: <T>(path: string, signal?: AbortSignal) => request<T>('GET', path, undefined, signal),
  getText,
  post: <T>(path: string, body?: unknown, signal?: AbortSignal) => request<T>('POST', path, body, signal),
  put: <T = void>(path: string, body?: unknown) => request<T>('PUT', path, body),
  patch: <T>(path: string, body?: unknown) => request<T>('PATCH', path, body),
  delete: <T = void>(path: string, body?: unknown) => request<T>('DELETE', path, body),
}

export function isApiError(e: unknown): e is ApiError {
  return e instanceof ApiError
}

export function isInvalidCursor(e: unknown): boolean {
  return isApiError(e) && e.code === 'invalid_cursor'
}

export function isAbortError(e: unknown): boolean {
  return e instanceof DOMException && e.name === 'AbortError'
}
