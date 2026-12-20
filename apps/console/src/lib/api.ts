import {
  clearAuthExpired,
  CONSOLE_AUTH_EXPIRED_MESSAGE,
  markAuthExpired,
} from './authState'
import { networkState } from './networkState'
import { notify } from './notify'
import { isTelemetryEndpoint, reportClientEvent, sanitizeErrorReason } from './telemetry'
import type {
  AgentDispatchAck,
  AgyAccountsResponse,
  AgyQuotaRefreshResponse,
  AuditBoardResponse,
  AuditResponse,
  AuditRow,
  AuditViewFilter,
  AuthSession,
  ChannelRolesInput,
  ChannelRolesResponse,
  ContactProfileUpdateInput,
  ContactProfileUpdateResponse,
  ContactsResponse,
  CreateTodoInput,
  CronJobItem,
  CronJobMutationInput,
  DeliverablesResponse,
  DreamConfigUpdatePayload,
  DreamPayload,
  DreamRunRequest,
  DreamRunResponse,
  IdentityInfo,
  InboxResponse,
  KnowledgeMemoryResponse,
  KnowledgePersonaResponse,
  MeshFlushResponse,
  MeshPeerSendRequest,
  MeshPeerSendResponse,
  MeshPeerSessionsResponse,
  MeshPingResponse,
  MeshTopologyResponse,
  OverviewResponse,
  PatchSwitchesInput,
  PatchTodoInput,
  RuntimeDispatchUpgradeResponse,
  RuntimeReconcileResponse,
  RuntimeWatchResponse,
  SkillCheckUpdatesResponse,
  SkillDetailResponse,
  SkillDispatchUpgradeResponse,
  SkillsResponse,
  SkillViewFilter,
  SpaceTextChunkResponse,
  SwitchesResponse,
  SyncPersonaIdentityResponse,
  TeamAddLinkInput,
  TeamEnrollInput,
  TeamTopologyResponse,
  TeamUpdateMemberInput,
  TodoColumn,
  TodoItem,
  TodosResponse,
  UpdatePersonaDialsInput,
  UpdatePersonaDialsResponse,
} from './types'

export class ApiError extends Error {
  readonly status: number
  readonly code?: string

  constructor(status: number, message: string, code?: string) {
    super(message)
    this.name = 'ApiError'
    this.status = status
    this.code = code
  }
}

export type DemoScenario = 'default' | 'quota-hibernate' | 'steward' | 'host-no-slack'

export function getDemoScenario(): DemoScenario | null {
  if (!import.meta.env.DEV) return null
  if (typeof window === 'undefined') return null
  const val = new URLSearchParams(window.location.search).get('demo')
  if (val === '1') return 'default'
  if (val === 'quota-hibernate') return 'quota-hibernate'
  if (val === 'steward') return 'steward'
  if (val === 'host-no-slack') return 'host-no-slack'
  return null
}

export function isDemoMode(): boolean {
  return getDemoScenario() !== null
}

type DemoApiModule = typeof import('./demo-fallback').demoApi
let demoApiPromise: Promise<DemoApiModule> | null = null

function loadDemoApi(): Promise<DemoApiModule> {
  if (!import.meta.env.DEV) {
    return Promise.reject(new Error('Demo fallback is unavailable in production builds'))
  }
  if (!demoApiPromise) {
    demoApiPromise = import('./demo-fallback').then((mod) => mod.demoApi)
  }
  return demoApiPromise
}

export interface CsrfTokenChangeEvent {
  csrfToken: string
  rotatedAt: string
  source: 'rotate' | 'session'
}

export type CsrfTokenChangeListener = (event: CsrfTokenChangeEvent) => void

let cachedCsrfToken: string | null = null
let csrfGeneration = 0
let sessionPromise: Promise<AuthSession> | null = null
const csrfListeners = new Set<CsrfTokenChangeListener>()

export function subscribeCsrfTokenChange(listener: CsrfTokenChangeListener): () => void {
  csrfListeners.add(listener)
  return () => {
    csrfListeners.delete(listener)
  }
}

function emitCsrfTokenChange(csrfToken: string, source: 'rotate' | 'session'): void {
  const event: CsrfTokenChangeEvent = {
    csrfToken,
    rotatedAt: new Date().toISOString(),
    source,
  }
  for (const listener of csrfListeners) {
    try {
      listener(event)
    } catch {
      // Isolate listener failures from API calls
    }
  }
}

export function getCachedCsrfToken(): string | null {
  return cachedCsrfToken
}

export function setCsrfToken(token: string, source: 'rotate' | 'session' = 'session'): void {
  csrfGeneration += 1
  cachedCsrfToken = token
  sessionPromise = null
  clearAuthExpired()
  emitCsrfTokenChange(token, source)
}

async function parseErrorResponse(res: Response): Promise<ApiError> {
  let msg = `请求失败 (${res.status})`
  let code: string | undefined
  try {
    const data = (await res.json()) as { error?: string; message?: string; code?: string }
    if (data.message) msg = data.message
    else if (data.error) msg = data.error
    code = data.code ?? (typeof data.error === 'string' && !data.error.includes(' ') ? data.error : undefined)
  } catch {
    // Keep status fallback message
  }
  if (res.status === 401) {
    msg = CONSOLE_AUTH_EXPIRED_MESSAGE
  }
  return new ApiError(res.status, msg, code)
}

async function ensureCsrfToken(): Promise<string> {
  if (cachedCsrfToken) return cachedCsrfToken
  const session = await api.getAuthSession()
  return session.csrf_token
}

function stripQuery(path: string): string {
  return path.split('?')[0] ?? path
}

function isAbortError(err: unknown): boolean {
  return Boolean(err && typeof err === 'object' && (err as { name?: unknown }).name === 'AbortError')
}

networkState.registerNotifier((title, description, dedupeId) => {
  notify.info(title, {
    id: dedupeId,
    description,
    duration: 3500,
  })
})

async function requestJson<T>(
  path: string,
  options: {
    method?: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'
    body?: unknown
    signal?: AbortSignal
    _csrfRetried?: boolean
  } = {},
): Promise<T> {
  const method = options.method ?? 'GET'
  const isMutation = method !== 'GET'
  if (isMutation) {
    networkState.assertMutationAllowed()
  }
  const startedAt = Date.now()
  const headers: Record<string, string> = {
    Accept: 'application/json',
  }

  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json'
  }

  if (isMutation) {
    const csrf = await ensureCsrfToken()
    if (csrf) {
      headers['X-Moss-CSRF'] = csrf
    }
  }

  let res: Response
  try {
    res = await fetch(path, {
      method,
      credentials: 'same-origin',
      headers,
      body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
      signal: options.signal,
    })
  } catch (err) {
    if (!options.signal?.aborted && !isAbortError(err)) {
      networkState.recordFetchNetworkError()
      if (!isTelemetryEndpoint(path)) {
        const cleanPath = stripQuery(path)
        reportClientEvent({
          level: 'error',
          event: 'api_request_failed',
          reason: `${method} ${cleanPath}: ${sanitizeErrorReason(err, 'network_error')}`,
          duration_ms: Date.now() - startedAt,
          data: {
            method,
            path: cleanPath,
            kind: 'network',
          },
        })
      }
    }
    throw err
  }

  networkState.recordFetchSuccess()

  if (!res.ok) {
    const apiErr = await parseErrorResponse(res)
    if (apiErr.status === 401 && !options.signal?.aborted) {
      markAuthExpired()
    }
    if (
      isMutation &&
      !options._csrfRetried &&
      apiErr.status === 403 &&
      apiErr.code === 'csrf_invalid' &&
      !options.signal?.aborted
    ) {
      cachedCsrfToken = null
      const refreshed = await api.getAuthSession(true)
      if (refreshed.csrf_token && !options.signal?.aborted) {
        return requestJson<T>(path, { ...options, _csrfRetried: true })
      }
    }
    if (apiErr.status >= 500 && !options.signal?.aborted && !isTelemetryEndpoint(path)) {
      const cleanPath = stripQuery(path)
      reportClientEvent({
        level: 'error',
        event: 'api_request_failed',
        reason: `${method} ${cleanPath} (${apiErr.status}): ${sanitizeErrorReason(apiErr.message, 'server_error')}`,
        duration_ms: Date.now() - startedAt,
        data: {
          method,
          path: cleanPath,
          status: apiErr.status,
          ...(apiErr.code ? { code: apiErr.code } : {}),
        },
      })
    }
    throw apiErr
  }

  clearAuthExpired()
  return (await res.json()) as T
}

export const api = {
  async getAuthSession(force = false): Promise<AuthSession> {
    if (import.meta.env.DEV && isDemoMode()) {
      const demo = await loadDemoApi()
      const s = demo.getSession()
      if (!cachedCsrfToken || force) {
        setCsrfToken(s.csrf_token, 'session')
      }
      return { ...s, csrf_token: cachedCsrfToken ?? s.csrf_token }
    }
    if (!force && sessionPromise) return sessionPromise
    const requestGen = csrfGeneration
    const req = requestJson<AuthSession>('/api/v1/auth/session')
      .then((session) => {
        if (requestGen === csrfGeneration && session.csrf_token) {
          cachedCsrfToken = session.csrf_token
          emitCsrfTokenChange(session.csrf_token, 'session')
        }
        return session
      })
      .finally(() => {
        if (sessionPromise === req) {
          sessionPromise = null
        }
      })
    sessionPromise = req
    return req
  },

  async getIdentity(signal?: AbortSignal): Promise<IdentityInfo> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getIdentity()
    return requestJson<IdentityInfo>('/api/v1/identity', { signal })
  },

  async getOverview(signal?: AbortSignal): Promise<OverviewResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getOverview()
    const res = await requestJson<OverviewResponse>('/api/v1/overview', { signal })
    if (res.network) {
      networkState.updateDaemonStatus(res.network)
    }
    return res
  },

  async dispatchOverviewDiagnose(
    stationId: string,
    stationName?: string,
  ): Promise<AgentDispatchAck> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-diag-${Date.now()}`, bot_name: 'Moss' }
    }
    return requestJson<AgentDispatchAck>('/api/v1/overview/dispatch-diagnose', {
      method: 'POST',
      body: { station_id: stationId, ...(stationName ? { station_name: stationName } : {}) },
    })
  },

  async getTodos(signal?: AbortSignal): Promise<TodosResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getTodos()
    return requestJson<TodosResponse>('/api/v1/todos', { signal })
  },

  async createTodo(input: CreateTodoInput): Promise<TodoItem> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).createTodo(input)
    return requestJson<TodoItem>('/api/v1/todos', { method: 'POST', body: input })
  },

  async dispatchTodoToMoss(prompt: string): Promise<{ ok: boolean; queued: boolean; id: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-${Date.now()}` }
    }
    return requestJson<{ ok: boolean; queued: boolean; id: string }>('/api/v1/todos/dispatch', {
      method: 'POST',
      body: { prompt },
    })
  },

  async patchTodo(id: string, input: PatchTodoInput): Promise<TodoItem> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).patchTodo(id, input)
    return requestJson<TodoItem>(`/api/v1/todos/${encodeURIComponent(id)}`, {
      method: 'PATCH',
      body: input,
    })
  },

  async moveTodo(id: string, column: TodoColumn, order?: number): Promise<TodoItem> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).moveTodo(id, column, order)
    return requestJson<TodoItem>(`/api/v1/todos/${encodeURIComponent(id)}/move`, {
      method: 'POST',
      body: { column, ...(order !== undefined ? { order } : {}) },
    })
  },

  async deleteTodo(id: string): Promise<{ deleted: boolean; id: string }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).deleteTodo(id)
    return requestJson<{ deleted: boolean; id: string }>(
      `/api/v1/todos/${encodeURIComponent(id)}`,
      { method: 'DELETE' },
    )
  },

  async dispatchTodoItem(
    id: string,
    mode: 'advance' | 'decompose' = 'advance',
  ): Promise<AgentDispatchAck> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-todo-${Date.now()}`, bot_name: 'Moss' }
    }
    return requestJson<AgentDispatchAck>(
      `/api/v1/todos/${encodeURIComponent(id)}/dispatch`,
      { method: 'POST', body: { mode } },
    )
  },

  async getDeliverables(
    params?: { offset?: number; limit?: number } | AbortSignal,
    signal?: AbortSignal,
  ): Promise<DeliverablesResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getDeliverables()
    const isSignal = params instanceof AbortSignal
    const opts = isSignal ? undefined : params
    const sig = isSignal ? params : signal
    const sp = new URLSearchParams()
    if (opts?.offset !== undefined) sp.set('offset', String(opts.offset))
    if (opts?.limit !== undefined) sp.set('limit', String(opts.limit))
    const qs = sp.toString()
    return requestJson<DeliverablesResponse>(`/api/v1/deliverables${qs ? `?${qs}` : ''}`, {
      signal: sig,
    })
  },

  async getInbox(
    params?: { offset?: number; limit?: number } | AbortSignal,
    signal?: AbortSignal,
  ): Promise<InboxResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getInbox()
    const isSignal = params instanceof AbortSignal
    const opts = isSignal ? undefined : params
    const sig = isSignal ? params : signal
    const sp = new URLSearchParams()
    if (opts?.offset !== undefined) sp.set('offset', String(opts.offset))
    if (opts?.limit !== undefined) sp.set('limit', String(opts.limit))
    const qs = sp.toString()
    return requestJson<InboxResponse>(`/api/v1/inbox${qs ? `?${qs}` : ''}`, { signal: sig })
  },

  async getFileTextChunk(
    scope: 'outbox' | 'inbox',
    path: string,
    options?: { offset?: number; maxBytes?: number; signal?: AbortSignal },
  ): Promise<SpaceTextChunkResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).getFileTextChunk(scope, path, options)
    }
    const sp = new URLSearchParams()
    sp.set('scope', scope)
    sp.set('path', path)
    if (options?.offset !== undefined && options.offset > 0) {
      sp.set('offset', String(Math.floor(options.offset)))
    }
    if (options?.maxBytes !== undefined && options.maxBytes > 0) {
      sp.set('max_bytes', String(Math.floor(options.maxBytes)))
    }
    return requestJson<SpaceTextChunkResponse>(`/api/v1/files/text-chunk?${sp.toString()}`, {
      signal: options?.signal,
    })
  },

  async dispatchInboxAction(
    action: 'inspect' | 'cleanup',
    relPath?: string,
  ): Promise<AgentDispatchAck> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-inbox-${Date.now()}`, bot_name: 'Moss' }
    }
    return requestJson<AgentDispatchAck>('/api/v1/inbox/dispatch-action', {
      method: 'POST',
      body: { action, ...(relPath ? { rel_path: relPath } : {}) },
    })
  },

  async getKnowledgeMemory(
    params: { scope?: string; category?: string; q?: string } = {},
    signal?: AbortSignal,
  ): Promise<KnowledgeMemoryResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).getKnowledgeMemory(params.scope)
    }
    const sp = new URLSearchParams()
    if (params.scope) sp.set('scope', params.scope)
    if (params.category) sp.set('category', params.category)
    if (params.q) sp.set('q', params.q)
    const qs = sp.toString()
    return requestJson<KnowledgeMemoryResponse>(
      `/api/v1/knowledge/memory${qs ? `?${qs}` : ''}`,
      { signal },
    )
  },

  async getKnowledgePersona(signal?: AbortSignal): Promise<KnowledgePersonaResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getKnowledgePersona()
    return requestJson<KnowledgePersonaResponse>('/api/v1/knowledge/persona', { signal })
  },

  async updatePersonaDials(
    input: UpdatePersonaDialsInput,
  ): Promise<UpdatePersonaDialsResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).updatePersonaDials(input)
    }
    return requestJson<UpdatePersonaDialsResponse>('/api/v1/knowledge/persona/dials', {
      method: 'POST',
      body: input,
    })
  },

  async getDream(signal?: AbortSignal): Promise<DreamPayload> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getDream()
    return requestJson<DreamPayload>('/api/v1/knowledge/dream', { signal })
  },

  async updateDreamConfig(patch: DreamConfigUpdatePayload): Promise<DreamPayload> {
    networkState.assertMutationAllowed('更新夜间整理设置')
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).updateDreamConfig(patch)
    }
    return requestJson<DreamPayload>('/api/v1/knowledge/dream/config', {
      method: 'POST',
      body: patch,
    })
  },

  async runDream(req: DreamRunRequest = {}): Promise<DreamRunResponse> {
    networkState.assertMutationAllowed('立即执行夜间整理')
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).runDream(req)
    }
    return requestJson<DreamRunResponse>('/api/v1/knowledge/dream/run', {
      method: 'POST',
      body: req,
    })
  },

  async syncPersonaIdentity(force = true): Promise<SyncPersonaIdentityResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { synced: true, name: 'Moss', updated_files: ['IDENTITY.md', 'SOUL.md'] }
    }
    return requestJson<SyncPersonaIdentityResponse>('/api/v1/knowledge/sync-identity', {
      method: 'POST',
      body: { force },
    })
  },

  async dispatchKnowledgeTidy(
    action: 'compact-memory' | 'polish-persona',
    target?: string,
  ): Promise<AgentDispatchAck> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-tidy-${Date.now()}`, bot_name: 'Moss' }
    }
    return requestJson<AgentDispatchAck>('/api/v1/knowledge/dispatch-tidy', {
      method: 'POST',
      body: { action, ...(target ? { target } : {}) },
    })
  },

  async openKnowledgeFinder(subdir?: string): Promise<{ opened: boolean; target: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { opened: true, target: subdir ? `<home>/${subdir}/` : '<home>/' }
    }
    return requestJson<{ opened: boolean; target: string }>('/api/v1/knowledge/open-finder', {
      method: 'POST',
      body: subdir ? { subdir } : {},
    })
  },

  async saveKnowledgeDoc(
    relPath: string,
    body: string,
  ): Promise<{ saved: boolean; rel_path: string; body: string; updated_at: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return {
        saved: true,
        rel_path: relPath,
        body: body.trim(),
        updated_at: new Date().toISOString(),
      }
    }
    return requestJson<{ saved: boolean; rel_path: string; body: string; updated_at: string }>(
      '/api/v1/knowledge/doc',
      {
        method: 'PUT',
        body: { rel_path: relPath, body },
      },
    )
  },

  async getContacts(signal?: AbortSignal): Promise<ContactsResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getContacts()
    return requestJson<ContactsResponse>('/api/v1/contacts', { signal })
  },

  async revealContactNotes(uid: string): Promise<{ uid: string; private_notes: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { uid, private_notes: '偏好简洁数字与直接结论（已记录至 audit.jsonl）' }
    }
    return requestJson<{ uid: string; private_notes: string }>(
      `/api/v1/contacts/${encodeURIComponent(uid)}/reveal-notes`,
      { method: 'POST' },
    )
  },

  async setContactFollow(
    uid: string,
    followed: boolean,
  ): Promise<{ ok: boolean; uid: string; followed: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).setContactFollow(uid, followed)
    }
    return requestJson<{ ok: boolean; uid: string; followed: boolean }>(
      `/api/v1/contacts/${encodeURIComponent(uid)}/follow`,
      { method: 'POST', body: { followed } },
    )
  },

  async updateContactProfile(
    uid: string,
    input: ContactProfileUpdateInput,
  ): Promise<ContactProfileUpdateResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).updateContactProfile(uid, input)
    }
    return requestJson<ContactProfileUpdateResponse>(
      `/api/v1/contacts/${encodeURIComponent(uid)}/profile`,
      { method: 'POST', body: input },
    )
  },

  async setChannelRoles(
    cid: string,
    payload: ChannelRolesInput,
  ): Promise<ChannelRolesResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).setChannelRoles(cid, payload)
    }
    return requestJson<ChannelRolesResponse>(
      `/api/v1/channels/${encodeURIComponent(cid)}/roles`,
      { method: 'POST', body: payload },
    )
  },

  async teamTopology(signal?: AbortSignal): Promise<TeamTopologyResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamTopology()
    return requestJson<TeamTopologyResponse>('/api/v1/team/topology', { signal })
  },

  async teamEnroll(
    payload: TeamEnrollInput,
  ): Promise<TeamTopologyResponse | { ok?: boolean; sync_status?: string; sync_message?: string }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamEnroll(payload)
    return requestJson<
      TeamTopologyResponse | { ok?: boolean; sync_status?: string; sync_message?: string }
    >('/api/v1/team/enroll', {
      method: 'POST',
      body: payload,
    })
  },

  async teamUnenroll(slot_id: string): Promise<TeamTopologyResponse | { ok?: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamUnenroll(slot_id)
    return requestJson<TeamTopologyResponse | { ok?: boolean }>('/api/v1/team/unenroll', {
      method: 'POST',
      body: { slot_id },
    })
  },

  async teamUpdateMember(
    payload: TeamUpdateMemberInput,
  ): Promise<TeamTopologyResponse | { ok?: boolean; sync_status?: string; sync_message?: string }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamUpdateMember(payload)
    return requestJson<
      TeamTopologyResponse | { ok?: boolean; sync_status?: string; sync_message?: string }
    >('/api/v1/team/member', {
      method: 'PATCH',
      body: payload,
    })
  },

  async teamSync(
    slot_id: string,
    force = false,
  ): Promise<{ ok?: boolean; synced?: boolean; sync_status?: string; message?: string }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamSync(slot_id)
    return requestJson<{ ok?: boolean; synced?: boolean; sync_status?: string; message?: string }>(
      '/api/v1/team/sync',
      {
        method: 'POST',
        body: { slot_id, force },
      },
    )
  },

  async teamAddLink(payload: TeamAddLinkInput): Promise<TeamTopologyResponse | { ok?: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).teamAddLink(payload)
    return requestJson<TeamTopologyResponse | { ok?: boolean }>('/api/v1/team/links', {
      method: 'POST',
      body: payload,
    })
  },

  async teamRemoveLink(
    from_slot_id: string,
    to_slot_id: string,
  ): Promise<TeamTopologyResponse | { ok?: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return (await loadDemoApi()).teamRemoveLink(from_slot_id, to_slot_id)
    }
    return requestJson<TeamTopologyResponse | { ok?: boolean }>('/api/v1/team/links', {
      method: 'DELETE',
      body: { from_slot_id, to_slot_id },
    })
  },

  async setMemberStopMute(
    slotId: string,
    muted: boolean,
  ): Promise<{ ok: boolean; slot_id: string; stop_notify_muted: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, slot_id: slotId, stop_notify_muted: muted }
    }
    return requestJson<{ ok: boolean; slot_id: string; stop_notify_muted: boolean }>(
      `/api/v1/team/member/${encodeURIComponent(slotId)}/mute-stop`,
      {
        method: 'POST',
        body: { muted },
      },
    )
  },

  async getAudit(
    params: {
      view?: AuditViewFilter
      plane?: string
      result?: string
      scope?: string
      q?: string
      page?: number
      page_size?: number
    } = {},
    signal?: AbortSignal,
  ): Promise<AuditResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getAudit()
    const sp = new URLSearchParams()
    if (params.view) sp.set('view', params.view)
    if (params.plane && params.plane !== 'ALL') sp.set('plane', params.plane)
    if (params.result && params.result !== 'ALL') sp.set('result', params.result)
    if (params.scope) sp.set('scope', params.scope)
    if (params.q) sp.set('q', params.q)
    if (params.page !== undefined) sp.set('page', String(params.page))
    if (params.page_size !== undefined) sp.set('page_size', String(params.page_size))
    const qs = sp.toString()
    return requestJson<AuditResponse>(`/api/v1/audit${qs ? `?${qs}` : ''}`, { signal })
  },

  async getAuditById(id: string, signal?: AbortSignal): Promise<AuditRow | null> {
    if (import.meta.env.DEV && isDemoMode()) {
      const res = await (await loadDemoApi()).getAudit()
      return res.rows.find((row) => row.id === id) ?? null
    }
    try {
      return await requestJson<AuditRow>(`/api/v1/audit/${encodeURIComponent(id)}`, { signal })
    } catch {
      const res = await this.getAudit({ scope: '30d', page_size: 200 }, signal)
      return res.rows.find((row) => row.id === id) ?? null
    }
  },

  async getAuditBoard(
    range: '24h' | '7d' | '30d' = '24h',
    signal?: AbortSignal,
  ): Promise<AuditBoardResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getAuditBoard(range)
    return requestJson<AuditBoardResponse>(`/api/v1/audit/board?range=${range}`, { signal })
  },

  async dispatchAuditTriage(id: string): Promise<AgentDispatchAck> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id: `demo-triage-${Date.now()}`, bot_name: 'Moss' }
    }
    return requestJson<AgentDispatchAck>('/api/v1/audit/dispatch-triage', {
      method: 'POST',
      body: { id },
    })
  },

  async getSkills(
    params: {
      view?: SkillViewFilter
      guard?: string
      scope?: string
      q?: string
    } = {},
    signal?: AbortSignal,
  ): Promise<SkillsResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getSkills()
    const sp = new URLSearchParams()
    if (params.view) sp.set('view', params.view)
    if (params.guard && params.guard !== 'ALL') sp.set('guard', params.guard)
    if (params.scope) sp.set('scope', params.scope)
    if (params.q) sp.set('q', params.q)
    const qs = sp.toString()
    return requestJson<SkillsResponse>(`/api/v1/skills${qs ? `?${qs}` : ''}`, { signal })
  },

  async getSkillDetail(id: string, signal?: AbortSignal): Promise<SkillDetailResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getSkillDetail(id)
    return requestJson<SkillDetailResponse>(`/api/v1/skills/${encodeURIComponent(id)}`, {
      signal,
    })
  },

  async resetBuiltinSkillOverride(name: string): Promise<{ ok: boolean; reset: boolean }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, reset: true }
    }
    return requestJson<{ ok: boolean; reset: boolean }>(
      `/api/v1/skills/builtin/${encodeURIComponent(name)}/override/reset`,
      { method: 'POST' },
    )
  },

  async checkSkillUpdates(): Promise<SkillCheckUpdatesResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return {
        checked_at: new Date().toISOString(),
        checked_repos: 2,
        failed_repos: 0,
        updates_available: 1,
        drift: 0,
        message: '已检查 2 个上游仓库，发现 1 项技能有新版本。',
      }
    }
    return requestJson<SkillCheckUpdatesResponse>('/api/v1/skills/check-updates', {
      method: 'POST',
    })
  },

  async dispatchSkillUpgrade(skills?: string[]): Promise<SkillDispatchUpgradeResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      const count = skills?.length ?? 1
      return {
        ok: true,
        queued: true,
        id: 'demo-upgrade-1',
        command: skills?.length === 1 ? `%skills-upgrade ${skills[0]}` : '%skills-upgrade',
        target_count: count,
        message: `已向 Moss 派发 %skills-upgrade 指令（共 ${count} 项待处理）。`,
      }
    }
    return requestJson<SkillDispatchUpgradeResponse>('/api/v1/skills/dispatch-upgrade', {
      method: 'POST',
      body: skills && skills.length > 0 ? { skills } : {},
    })
  },

  async getRuntimeWatch(signal?: AbortSignal): Promise<RuntimeWatchResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getRuntimeWatch()
    return requestJson<RuntimeWatchResponse>('/api/v1/runtime/watch', { signal })
  },

  async getMeshTopology(signal?: AbortSignal): Promise<MeshTopologyResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getMeshTopology()
    return requestJson<MeshTopologyResponse>('/api/v1/mesh/topology', { signal })
  },

  async pingMeshPeer(peer: string): Promise<MeshPingResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).pingMeshPeer(peer)
    return requestJson<MeshPingResponse>('/api/v1/mesh/ping', {
      method: 'POST',
      body: { peer },
    })
  },

  async flushMeshOutbox(peer?: string): Promise<MeshFlushResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).flushMeshOutbox(peer)
    return requestJson<MeshFlushResponse>('/api/v1/mesh/flush', {
      method: 'POST',
      body: peer ? { peer } : {},
    })
  },

  async getMeshPeerSessions(
    peer: string,
    options?: { all?: boolean },
    signal?: AbortSignal,
  ): Promise<MeshPeerSessionsResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      const nowMs = Date.now()
      const isSleeping = peer === 'home-mini'
      if (isSleeping) {
        return {
          ok: false,
          peer,
          zone: 'home',
          transport: 'none',
          rtt_ms: null,
          hop_count: 2,
          via_hub: 'home-hub',
          sessions: [],
          error: '对端当前休眠中',
        }
      }
      return {
        ok: true,
        peer,
        zone: peer.startsWith('office') ? 'office' : 'home',
        transport: 'ws',
        rtt_ms: peer === 'home-hub' ? 11 : 22,
        hop_count: 1,
        via_hub: null,
        sessions: [
          {
            slot_id: 'slot-api-gateway',
            name: 'api-gateway',
            agent: 'agy',
            status: 'running',
            activity: 'working',
            busy: true,
            attention: null,
            cwd_label: 'api-gateway',
            last_active_ms: nowMs - 15_000,
          },
          {
            slot_id: 'slot-ops-digest',
            name: 'ops-digest',
            agent: 'claude',
            status: 'running',
            activity: 'idle',
            busy: false,
            attention: null,
            cwd_label: 'ops-digest',
            last_active_ms: nowMs - 180_000,
          },
        ],
        error: null,
      }
    }
    const qs = options?.all ? '?all=1' : ''
    return requestJson<MeshPeerSessionsResponse>(
      `/api/v1/mesh/peers/${encodeURIComponent(peer)}/sessions${qs}`,
      { signal },
    )
  },

  async sendMeshPeerMessage(
    peer: string,
    body: MeshPeerSendRequest,
  ): Promise<MeshPeerSendResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      const isSleeping = peer === 'home-mini'
      return {
        ok: true,
        peer,
        slot: body.slot,
        message_id: `demo-mesh-msg-${Date.now().toString(36)}`,
        delivered: !isSleeping,
        queued: isSleeping,
        transport: isSleeping ? 'outbox' : 'ws',
        rtt_ms: isSleeping ? null : 14,
        delivery_status: isSleeping ? 'queued' : 'delivered',
        error: null,
      }
    }
    return requestJson<MeshPeerSendResponse>(
      `/api/v1/mesh/peers/${encodeURIComponent(peer)}/send`,
      {
        method: 'POST',
        body,
      },
    )
  },

  /** Resolves `null` when the daemon predates the endpoint (404), so callers can hide the card. */
  async getAgyAccounts(signal?: AbortSignal): Promise<AgyAccountsResponse | null> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getAgyAccounts()
    try {
      return await requestJson<AgyAccountsResponse>('/api/v1/agy/accounts', { signal })
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) return null
      throw err
    }
  },

  /** Triggers a live agy quota probe and returns updated hibernation + accounts state. */
  async refreshAgyQuota(): Promise<AgyQuotaRefreshResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).refreshAgyQuota()
    return requestJson<AgyQuotaRefreshResponse>('/api/v1/agy/quota/refresh', {
      method: 'POST',
    })
  },

  async checkRuntimeWatch(): Promise<RuntimeWatchResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getRuntimeWatch()
    return requestJson<RuntimeWatchResponse>('/api/v1/runtime/check', { method: 'POST' })
  },

  async reconcileRuntimeEnv(): Promise<RuntimeReconcileResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return {
        ok: true,
        updated_count: 0,
        updated: [],
        message: 'Hooks、t 别名与内置技能均已是最新。',
      }
    }
    return requestJson<RuntimeReconcileResponse>('/api/v1/runtime/reconcile', {
      method: 'POST',
    })
  },

  async dispatchRuntimeUpgrade(
    target: 'all' | 'claude' | 'agy' = 'all',
  ): Promise<RuntimeDispatchUpgradeResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return {
        ok: true,
        queued: true,
        id: 'demo-rt-upgrade-1',
        target,
        command: target === 'all' ? '%runtime-upgrade' : `%runtime-upgrade ${target}`,
        message: '已向 Moss 派发 %runtime-upgrade 指令。',
      }
    }
    return requestJson<RuntimeDispatchUpgradeResponse>('/api/v1/runtime/dispatch-upgrade', {
      method: 'POST',
      body: { target },
    })
  },

  async getSwitches(signal?: AbortSignal): Promise<SwitchesResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).getSwitches()
    return requestJson<SwitchesResponse>('/api/v1/switches', { signal })
  },

  async patchSwitches(input: PatchSwitchesInput): Promise<SwitchesResponse> {
    if (import.meta.env.DEV && isDemoMode()) return (await loadDemoApi()).patchSwitches(input)
    return requestJson<SwitchesResponse>('/api/v1/switches', {
      method: 'PATCH',
      body: input,
    })
  },

  async createCronJob(payload: CronJobMutationInput): Promise<CronJobItem | SwitchesResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      const id = `demo-cron-${Date.now().toString(36)}`
      return {
        id,
        name: payload.name,
        trigger_kind: payload.trigger_kind,
        schedule: payload.schedule ?? '',
        run_at_ms: payload.run_at_ms ?? null,
        completed_at_ms: null,
        target_kind: payload.target_kind,
        target_id: payload.target_id ?? null,
        mode: payload.mode,
        prompt: payload.prompt ?? null,
        command: payload.command ?? null,
        enabled: payload.enabled ?? true,
        last_run_at: null,
      }
    }
    return requestJson<CronJobItem | SwitchesResponse>('/api/v1/cron', {
      method: 'POST',
      body: payload,
    })
  },

  async updateCronJob(
    id: string,
    payload: Partial<CronJobMutationInput>,
  ): Promise<CronJobItem | SwitchesResponse> {
    if (import.meta.env.DEV && isDemoMode()) {
      return {
        id,
        name: payload.name ?? id,
        trigger_kind: payload.trigger_kind ?? 'recurring',
        schedule: payload.schedule ?? '0 9 * * *',
        run_at_ms: payload.run_at_ms ?? null,
        completed_at_ms: null,
        target_kind: payload.target_kind ?? 'slack',
        target_id: payload.target_id ?? null,
        mode: payload.mode ?? 'agent',
        prompt: payload.prompt ?? null,
        command: payload.command ?? null,
        enabled: payload.enabled ?? true,
        last_run_at: null,
      }
    }
    return requestJson<CronJobItem | SwitchesResponse>(`/api/v1/cron/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: payload,
    })
  },

  async deleteCronJob(id: string): Promise<{ ok?: boolean; deleted?: boolean; id: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, deleted: true, id }
    }
    return requestJson<{ ok?: boolean; deleted?: boolean; id: string }>(
      `/api/v1/cron/${encodeURIComponent(id)}`,
      { method: 'DELETE' },
    )
  },

  async runCronJobNow(
    id: string,
  ): Promise<{ ok?: boolean; queued?: boolean; id: string; message?: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      return { ok: true, queued: true, id, message: '已触发立即执行（演示模式）' }
    }
    return requestJson<{ ok?: boolean; queued?: boolean; id: string; message?: string }>(
      `/api/v1/cron/${encodeURIComponent(id)}/run`,
      { method: 'POST' },
    )
  },

  async rotateWebToken(): Promise<{ rotated: boolean; csrf_token: string }> {
    if (import.meta.env.DEV && isDemoMode()) {
      const demoToken = `demo-rotated-csrf-${Date.now().toString(36)}`
      setCsrfToken(demoToken, 'rotate')
      return { rotated: true, csrf_token: demoToken }
    }
    const res = await requestJson<{ rotated: boolean; csrf_token: string }>(
      '/api/v1/switches/rotate-token',
      { method: 'POST' },
    )
    if (res.csrf_token) {
      setCsrfToken(res.csrf_token, 'rotate')
      return res
    }
    // Defensive fallback: if server rotated cookie without returning csrf_token inline, re-sync immediately.
    const refreshed = await api.getAuthSession(true)
    if (refreshed.csrf_token) {
      setCsrfToken(refreshed.csrf_token, 'rotate')
    }
    return {
      rotated: res.rotated,
      csrf_token: refreshed.csrf_token,
    }
  },
}
