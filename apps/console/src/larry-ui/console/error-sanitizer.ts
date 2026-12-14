// @larry-ui-source: components/console/error-sanitizer.ts
/**
 * Framework-free client/server error classifier, leak guard, and formatter.
 *
 * Defense-in-depth layer that translates opaque browser transport failures
 * (including edge/Access 302 CORS rejections surfaced as `TypeError: Failed to fetch`)
 * and shields operator UIs from ever exposing raw SQL, ORM queries, stack frames,
 * filesystem paths, or internal diagnostics even when a backend forgets to sanitize.
 */

export type ErrorStateKind = 'service' | 'network' | 'auth' | 'permission' | 'not-found'

export type ErrorStateLocale = 'zh' | 'en'

export interface ParsedFriendlyError {
  kind: ErrorStateKind
  message: string
  hint: string
  refCode: string | null
}

export interface ParseFriendlyErrorOptions {
  /** Explicit kind override when the caller already knows the failure category. */
  kind?: ErrorStateKind
  /** Fallback message used when the raw error is empty, technical, or opaque English. */
  fallback?: string
  /** Optional custom reassurance hint displayed below the primary message. */
  hint?: string
  /** Explicit correlation reference code (takes precedence over any code parsed from text). */
  refCode?: string | null
  /** Copy language for default messages and hints (`'zh'` default). */
  locale?: ErrorStateLocale
  /** Optional domain-specific regexes treated as unsafe technical output. */
  extraUnsafePatterns?: readonly RegExp[]
}

const TRANSIENT_FETCH_PATTERNS: readonly RegExp[] = [
  /^failed to fetch$/i,
  /^load failed$/i,
  /networkerror when attempting to fetch resource/i,
  /^fetch failed$/i,
  /the network connection was lost/i,
  /the internet connection appears to be offline/i,
  /\berr_http2\b/i,
  /\berr_connection/i,
  /\berr_network/i,
]

const AUTH_EXPIRED_PATTERNS: readonly RegExp[] = [
  /^access denied$/i,
  /^unauthorized$/i,
  /^unauthenticated$/i,
  /\bsession\s+expired\b/i,
  /\btoken\s+expired\b/i,
  /登录(?:态)?已过期/,
  /请重新登录/,
]

const PERMISSION_DENIED_PATTERNS: readonly RegExp[] = [
  /^forbidden$/i,
  /^permission denied$/i,
  /^insufficient permissions?$/i,
  /^权限不足/,
  /^无访问权限/,
  /^暂无权限/,
]

const NOT_FOUND_PATTERNS: readonly RegExp[] = [
  /^not found$/i,
  /^404\b/,
  /^页面不存在/,
  /^资源不存在/,
]

const UNSAFE_TECHNICAL_PATTERNS: readonly RegExp[] = [
  /failed\s+query:/i,
  /\bsqlite(?:_[a-z0-9_]+)?\b/i,
  /\bd1_(?:error|exec_error|dump_error|type_error)\b/i,
  /\b(?:pg|postgres|prisma|sequelize|typeorm|knex|mysql|mongo)[a-z]*error\b/i,
  /\b(?:no\s+such\s+(?:table|column|index)|relation\s+"[^"]+"\s+does\s+not\s+exist|column\s+"[^"]+"\s+does\s+not\s+exist)\b/i,
  /\b(?:unique|foreign\s+key|not\s+null|check)\s+constraint\s+failed\b/i,
  /\b(?:select|insert\s+into|update\s+\S+\s+set|delete\s+from)\b[\s\S]*\b(?:from|values|where|set)\b/i,
  /\bparams:\s*/i,
  /\bat\s+\S+\s*\([^)]*:\d+:\d+\)/,
  /(?:\/Users\/|\/home\/|\/var\/|\/app\/|\/src\/|file:\/\/|node_modules\/)/i,
  /^(?:TypeError|ReferenceError|RangeError|SyntaxError|URIError|EvalError|DrizzleError|DrizzleQueryError|PrismaClient\w*Error|DatabaseError):/i,
  /\b(?:cannot\s+read\s+propert|is\s+not\s+a\s+function|is\s+not\s+defined|undefined\s+is\s+not|null\s+is\s+not\s+an\s+object)\b/i,
  /\b[A-Z][A-Z0-9_]{2,}_(?:SECRET|KEY|TOKEN|PASSWORD|DSN|CREDENTIAL)\b/,
  /\b(?:cloudflare:workers|wrangler|ECONNREFUSED|ETIMEDOUT|ENOTFOUND|EAI_AGAIN|EPIPE|ECONNRESET)\b/i,
  /\bHTTP\s+5\d{2}\b/,
]

const REF_CODE_RE =
  /(?:[（(]\s*(?:参考码|错误码|追踪码)\s*[：:]\s*([a-z0-9][a-z0-9_-]{3,47})\s*[）)]|\(\s*(?:ref|refCode|request_id|trace_id)\s*:\s*([a-z0-9][a-z0-9_-]{3,47})\s*\)|\[\s*(?:ref|request_id|trace_id)\s*:\s*([a-z0-9][a-z0-9_-]{3,47})\s*\])/i

const CJK_RE = /[\u4e00-\u9fff]/

interface StructuredErrorLike {
  message?: unknown
  error?: unknown
  code?: unknown
  status?: unknown
  statusCode?: unknown
  refCode?: unknown
  requestId?: unknown
  traceId?: unknown
  name?: unknown
}

function asStructured(err: unknown): StructuredErrorLike | null {
  if (err && typeof err === 'object') return err as StructuredErrorLike
  return null
}

function readStringField(obj: StructuredErrorLike | null, key: keyof StructuredErrorLike): string | null {
  const val = obj?.[key]
  if (typeof val !== 'string') return null
  const trimmed = val.trim()
  return trimmed.length > 0 ? trimmed : null
}

function readStatusCode(err: unknown): number | null {
  const obj = asStructured(err)
  if (!obj) return null
  const raw = obj.status ?? obj.statusCode
  return typeof raw === 'number' && Number.isFinite(raw) ? raw : null
}

export function extractErrorMessage(err: unknown): string {
  if (err instanceof Error) return err.message.trim()
  if (typeof err === 'string') return err.trim()
  const obj = asStructured(err)
  if (obj) {
    const msg = readStringField(obj, 'message') ?? readStringField(obj, 'error')
    if (msg) return msg
  }
  return err == null ? '' : String(err).trim()
}

/** Extract a safe server correlation / trace reference code from an error object or message text. */
export function extractRefCode(input: unknown): string | null {
  const obj = asStructured(input)
  const direct =
    readStringField(obj, 'refCode') ??
    readStringField(obj, 'requestId') ??
    readStringField(obj, 'traceId')
  if (direct && /^[a-z0-9][a-z0-9_-]{2,63}$/i.test(direct)) return direct

  const text = typeof input === 'string' ? input : extractErrorMessage(input)
  if (!text) return null
  const match = REF_CODE_RE.exec(text)
  return match?.[1] ?? match?.[2] ?? match?.[3] ?? null
}

/** Return true when text contains raw SQL, stack frames, file paths, secret names, or runtime diagnostics. */
export function isUnsafeTechnicalMessage(
  message: string,
  extraPatterns?: readonly RegExp[],
): boolean {
  const trimmed = message.trim()
  if (!trimmed) return false
  if (UNSAFE_TECHNICAL_PATTERNS.some((re) => re.test(trimmed))) return true
  if (extraPatterns && extraPatterns.some((re) => re.test(trimmed))) return true
  return false
}

/** Return true when an error indicates expired authentication / session state (401). */
export function isAuthExpiredError(err: unknown): boolean {
  if (readStatusCode(err) === 401) return true
  if (err instanceof Error && (err.name === 'SessionExpiredError' || err.name === 'UnauthorizedError')) {
    return true
  }
  const msg = extractErrorMessage(err)
  if (!msg) return false
  return AUTH_EXPIRED_PATTERNS.some((re) => re.test(msg))
}

/** Return true when an error indicates missing RBAC / workspace permission (403). */
export function isPermissionDeniedError(err: unknown): boolean {
  if (readStatusCode(err) === 403) return true
  if (err instanceof Error && err.name === 'ForbiddenError') return true
  const msg = extractErrorMessage(err)
  if (!msg) return false
  return PERMISSION_DENIED_PATTERNS.some((re) => re.test(msg))
}

/** Return true when an error indicates a missing resource or route (404). */
export function isNotFoundError(err: unknown): boolean {
  if (readStatusCode(err) === 404) return true
  if (err instanceof Error && err.name === 'NotFoundError') return true
  const msg = extractErrorMessage(err)
  if (!msg) return false
  return NOT_FOUND_PATTERNS.some((re) => re.test(msg))
}

/** Return true when an error came from browser fetch transport failure or cross-origin redirect. */
export function isTransientFetchError(err: unknown): boolean {
  if (isAuthExpiredError(err)) return false
  if (err instanceof Error && err.name === 'AbortError') return true
  const msg = extractErrorMessage(err)
  if (!msg) return false
  return TRANSIENT_FETCH_PATTERNS.some((re) => re.test(msg))
}

interface LocaleCopy {
  serviceFallback: string
  serviceSanitized: string
  serviceHint: string
  serviceHintWithRef: string
  businessHint: string
  authMessage: string
  authHint: string
  networkMessage: string
  networkHint: string
  permissionMessage: string
  permissionHint: string
  notFoundMessage: string
  notFoundHint: string
  actionAuth: string
  actionNetwork: string
  actionFallback: string
  refWrapper: (msg: string, ref: string) => string
}

const COPY_BY_LOCALE: Record<ErrorStateLocale, LocaleCopy> = {
  zh: {
    serviceFallback: '数据都安好，它只是去倒了杯咖啡，点下重试叫它回来',
    serviceSanitized: '数据都安好，它只是去倒了杯咖啡，点下重试叫它回来',
    serviceHint: '若重试后仍未恢复，稍等片刻再试即可',
    serviceHintWithRef: '如果它磨蹭太久，复制下方参考码丢给研发同学就好',
    businessHint: '确认信息无误后可再试一次',
    authMessage: '重新验一下身份，马上把你送回刚才的页面',
    authHint: '筛选和视图状态都会为你留好',
    networkMessage: '当前连不上服务，顺手看看网络再点一下重试',
    networkHint: '网络恢复后点击重试即可继续',
    permissionMessage: '当前账号还差一张通行证，找管理员开个门就能进',
    permissionHint: '开通角色权限后刷新页面即可生效',
    notFoundMessage: '翻遍了也没找到它，不如回首页换条路逛逛',
    notFoundHint: '请确认链接地址是否有误',
    actionAuth: '登录小门票过期啦，请重新登录',
    actionNetwork: '信号好像去兜风了，检查网络后再试一次',
    actionFallback: '操作稍微开了个小差，请稍后再试',
    refWrapper: (msg, ref) => `${msg}（参考码：${ref}）`,
  },
  en: {
    serviceFallback: 'Your data is safe — the server just stepped out for coffee. Hit retry to nudge it back.',
    serviceSanitized: 'Your data is safe — the server just stepped out for coffee. Hit retry to nudge it back.',
    serviceHint: 'Wait a beat and try again if it is still waking up.',
    serviceHintWithRef: 'Still napping? Share the reference code below with support.',
    businessHint: 'Double-check your input and try once more.',
    authMessage: "Sign back in and we'll drop you right back where you left off.",
    authHint: 'Your filters and current view will be waiting.',
    networkMessage: "Can't reach the service right now — check your connection and try again.",
    networkHint: 'Hit retry once your network is back.',
    permissionMessage: 'Your account needs a quick pass here — ask an admin to unlock it.',
    permissionHint: 'Refresh after your role is updated.',
    notFoundMessage: "We looked everywhere and came up empty — let's head back home.",
    notFoundHint: 'Double-check the URL or pick another route.',
    actionAuth: 'Session pass timed out — please sign in again.',
    actionNetwork: 'Signal wandered off — check your connection and retry.',
    actionFallback: 'That hit a small snag — please try again shortly.',
    refWrapper: (msg, ref) => `${msg} (ref: ${ref})`,
  },
}

function normalizeOptions(
  optionsOrFallback?: string | ParseFriendlyErrorOptions,
): ParseFriendlyErrorOptions {
  if (typeof optionsOrFallback === 'string') return { fallback: optionsOrFallback }
  return optionsOrFallback ?? {}
}

function isSafeOperatorBusinessMessage(stripped: string, locale: ErrorStateLocale): boolean {
  if (!stripped || stripped.length > 220) return false
  // Always allow short clean Chinese business validation / conflict / RBAC copy.
  if (CJK_RE.test(stripped)) return true
  // In explicit English mode, allow short plain sentences without code-like punctuation.
  if (locale === 'en' && stripped.length <= 160 && !/[{}[\]`\\]|::|=>/.test(stripped)) {
    return true
  }
  return false
}

/**
 * Parse any thrown client or server error into calm, operator-friendly copy with an optional
 * server correlation `refCode`, strictly blocking raw SQL, stack frames, and internal diagnostics.
 */
export function parseFriendlyError(
  err: unknown,
  optionsOrFallback?: string | ParseFriendlyErrorOptions,
): ParsedFriendlyError {
  const opts = normalizeOptions(optionsOrFallback)
  const locale: ErrorStateLocale = opts.locale ?? 'zh'
  const copy = COPY_BY_LOCALE[locale]
  const fallback = opts.fallback ?? copy.serviceFallback

  const raw = extractErrorMessage(err)
  const extractedRef = extractRefCode(err)
  const refCode = opts.refCode !== undefined ? opts.refCode : extractedRef
  const stripped = raw.replace(REF_CODE_RE, '').trim()

  const resolvedKind: ErrorStateKind | null =
    opts.kind ??
    (isAuthExpiredError(err)
      ? 'auth'
      : isTransientFetchError(err)
        ? 'network'
        : isPermissionDeniedError(err)
          ? 'permission'
          : isNotFoundError(err)
            ? 'not-found'
            : null)

  if (resolvedKind === 'auth') {
    return {
      kind: 'auth',
      message: copy.authMessage,
      hint: opts.hint ?? copy.authHint,
      refCode,
    }
  }

  if (resolvedKind === 'network') {
    return {
      kind: 'network',
      message: copy.networkMessage,
      hint: opts.hint ?? copy.networkHint,
      refCode,
    }
  }

  if (resolvedKind === 'permission') {
    const safePermissionMsg =
      stripped &&
      !isUnsafeTechnicalMessage(stripped, opts.extraUnsafePatterns) &&
      isSafeOperatorBusinessMessage(stripped, locale)
        ? stripped
        : copy.permissionMessage
    return {
      kind: 'permission',
      message: safePermissionMsg,
      hint: opts.hint ?? copy.permissionHint,
      refCode,
    }
  }

  if (resolvedKind === 'not-found') {
    const safeNotFoundMsg =
      stripped &&
      !isUnsafeTechnicalMessage(stripped, opts.extraUnsafePatterns) &&
      isSafeOperatorBusinessMessage(stripped, locale)
        ? stripped
        : copy.notFoundMessage
    return {
      kind: 'not-found',
      message: safeNotFoundMsg,
      hint: opts.hint ?? copy.notFoundHint,
      refCode,
    }
  }

  if (!stripped || isUnsafeTechnicalMessage(stripped, opts.extraUnsafePatterns)) {
    return {
      kind: 'service',
      message: fallback,
      hint: opts.hint ?? (refCode ? copy.serviceHintWithRef : copy.serviceHint),
      refCode,
    }
  }

  if (refCode && stripped.startsWith('服务暂时遇到异常')) {
    return {
      kind: 'service',
      message: copy.serviceSanitized,
      hint: opts.hint ?? copy.serviceHintWithRef,
      refCode,
    }
  }

  if (isSafeOperatorBusinessMessage(stripped, locale)) {
    return {
      kind: 'service',
      message: stripped,
      hint: opts.hint ?? (refCode ? copy.serviceHintWithRef : copy.businessHint),
      refCode,
    }
  }

  return {
    kind: 'service',
    message: fallback,
    hint: opts.hint ?? (refCode ? copy.serviceHintWithRef : copy.serviceHint),
    refCode,
  }
}

/**
 * Format a server-function or mutation error into concise, leak-proof operator text
 * suitable for toasts and inline banners (never raw SQL, stack frames, or paths).
 */
export function formatActionError(
  err: unknown,
  optionsOrFallback?: string | ParseFriendlyErrorOptions,
): string {
  const opts = normalizeOptions(optionsOrFallback)
  const locale: ErrorStateLocale = opts.locale ?? 'zh'
  const copy = COPY_BY_LOCALE[locale]

  if (!opts.kind && isAuthExpiredError(err)) return copy.actionAuth
  if (!opts.kind && isTransientFetchError(err)) return copy.actionNetwork

  const parsed = parseFriendlyError(err, {
    ...opts,
    fallback: opts.fallback ?? copy.actionFallback,
  })
  return parsed.refCode ? copy.refWrapper(parsed.message, parsed.refCode) : parsed.message
}
