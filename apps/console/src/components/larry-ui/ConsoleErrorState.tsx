import {
  formatActionError,
  type ParseFriendlyErrorOptions,
} from '../../larry-ui/console/error-sanitizer'
import {
  ErrorState,
  type ErrorStateProps,
} from '../../larry-ui/console/error-state'
import {
  CONSOLE_AUTH_EXPIRED_MESSAGE,
  CONSOLE_AUTH_EXPIRED_TITLE,
  isConsoleAuthError,
} from '../../lib/authState'

export type ConsoleErrorStateProps = ErrorStateProps

export {
  CONSOLE_AUTH_EXPIRED_MESSAGE,
  CONSOLE_AUTH_EXPIRED_TITLE,
  isConsoleAuthError,
}

/**
 * Sanitizes any error into plain Chinese copy for toasts and inline banners,
 * never leaking raw English `"Authentication required"` or internal diagnostics.
 */
export function formatConsoleError(
  err: unknown,
  optionsOrFallback?: string | ParseFriendlyErrorOptions,
): string {
  if (isConsoleAuthError(err)) {
    return CONSOLE_AUTH_EXPIRED_MESSAGE
  }
  return formatActionError(err, optionsOrFallback)
}

/**
 * Thin cc-moss wrapper around larry-ui `ErrorState` / `FriendlyErrorState`:
 * - Normalizes raw localhost 401 / `"Authentication required"` errors into `kind="auth"`
 * - Supplies plain human Chinese recovery copy with zero CLI jargon or raw technical leaks
 */
export function ConsoleErrorState({
  kind,
  title,
  error,
  message,
  hint,
  retryLabel,
  onReauthenticate,
  onRetry,
  ...rest
}: Readonly<ConsoleErrorStateProps>) {
  const rawInput = error !== undefined ? error : message
  const isAuth = kind === 'auth' || isConsoleAuthError(rawInput)

  if (isAuth) {
    return (
      <ErrorState
        {...rest}
        kind="auth"
        title={title ?? CONSOLE_AUTH_EXPIRED_TITLE}
        error={rawInput}
        hint={hint ?? CONSOLE_AUTH_EXPIRED_MESSAGE}
        retryLabel={retryLabel ?? '重新检查'}
        onRetry={onRetry}
        onReauthenticate={onReauthenticate ?? onRetry}
      />
    )
  }

  return (
    <ErrorState
      {...rest}
      kind={kind}
      title={title}
      error={error}
      message={message}
      hint={hint}
      retryLabel={retryLabel}
      onRetry={onRetry}
      onReauthenticate={onReauthenticate}
    />
  )
}
