import { RiErrorWarningLine, RiRefreshLine, RiRestartLine } from '@remixicon/react'
import { Component, type ErrorInfo, type ReactNode } from 'react'
import { reportClientEvent, sanitizeErrorReason } from '../lib/telemetry'

export interface ErrorBoundaryProps {
  children: ReactNode
  /** Title displayed in the fallback card. */
  title?: string
  /** Optional guidance shown under the title. */
  description?: string
  /** Compact inline presentation for charts, canvases, and overlays. */
  compact?: boolean
  /** Resets captured error state automatically when this key changes (e.g. route path). */
  resetKey?: string | number
  /** Optional hook invoked when the user clicks the retry button. */
  onReset?: () => void
}

interface ErrorBoundaryState {
  error: Error | null
}

/**
 * Isolates runtime render errors so a single route, chart, or interactive panel
 * never white-screens the entire console.
 */
export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null }

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error }
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    if (import.meta.env.DEV) {
      console.error('[ErrorBoundary]', error, info.componentStack)
    }
    const componentStack = info.componentStack
      ?.split('\n')
      .map((line) => line.trim())
      .filter(Boolean)
      .slice(0, 4)
      .join(' > ')
    reportClientEvent({
      level: 'error',
      event: 'react_error_boundary',
      reason: sanitizeErrorReason(error, 'react_render_error'),
      data: {
        error_name: error.name || 'Error',
        ...(componentStack ? { component_stack: componentStack } : {}),
        ...(this.props.compact ? { compact: true } : {}),
      },
    })
  }

  componentDidUpdate(prevProps: Readonly<ErrorBoundaryProps>): void {
    if (this.state.error !== null && prevProps.resetKey !== this.props.resetKey) {
      this.setState({ error: null })
    }
  }

  private readonly handleRetry = (): void => {
    this.setState({ error: null })
    this.props.onReset?.()
  }

  private readonly handleReloadPage = (): void => {
    if (typeof window !== 'undefined') {
      window.location.reload()
    }
  }

  render(): ReactNode {
    const { error } = this.state
    if (!error) {
      return this.props.children
    }

    const title = this.props.title ?? '视图渲染异常'
    const description =
      this.props.description ??
      '当前区域遇到意外错误，已自动隔离影响范围，其他功能可继续使用。'
    const detailMessage = error.message?.trim() || '未知渲染错误'

    if (this.props.compact) {
      return (
        <div
          role="alert"
          data-slot="error-boundary-fallback"
          className="flex flex-wrap items-center justify-between gap-3 rounded-[var(--r-card)] border border-crimson-border bg-crimson-soft/75 px-4 py-3 text-xs text-crimson-ink"
        >
          <div className="flex min-w-0 items-start gap-2.5">
            <RiErrorWarningLine className="mt-0.5 size-4 shrink-0 text-crimson" aria-hidden="true" />
            <div className="min-w-0">
              <div className="font-semibold">{title}</div>
              <p className="mt-0.5 truncate opacity-90">{detailMessage}</p>
            </div>
          </div>
          <button
            type="button"
            onClick={this.handleRetry}
            className="inline-flex h-7.5 shrink-0 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-crimson-border bg-card px-2.5 text-xs font-semibold text-crimson-ink transition-colors hover:bg-crimson-soft"
          >
            <RiRefreshLine className="size-3.5" aria-hidden="true" />
            <span>重试</span>
          </button>
        </div>
      )
    }

    return (
      <div
        role="alert"
        data-slot="error-boundary-fallback"
        className="mx-auto my-6 max-w-lg rounded-[var(--r-card)] border border-border bg-card p-6 shadow-[var(--shadow-card)]"
      >
        <div className="flex items-start gap-3">
          <div className="inline-flex size-9 shrink-0 items-center justify-center rounded-[var(--r-control)] border border-crimson-border bg-crimson-soft text-crimson">
            <RiErrorWarningLine className="size-5" aria-hidden="true" />
          </div>
          <div className="min-w-0 flex-1">
            <h2 className="m-0 text-[15px] font-semibold text-foreground">{title}</h2>
            <p className="mt-1 text-xs leading-relaxed text-muted-foreground">{description}</p>
            <div className="mt-3 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-3 py-2 font-mono text-[11.5px] break-words text-muted-foreground">
              {detailMessage}
            </div>
            <div className="mt-4 flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={this.handleRetry}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3.5 text-xs font-semibold text-primary-foreground shadow-2xs transition-colors hover:bg-primary-hover"
              >
                <RiRefreshLine className="size-3.5" aria-hidden="true" />
                <span>重试</span>
              </button>
              <button
                type="button"
                onClick={this.handleReloadPage}
                className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-foreground transition-colors hover:border-border-control hover:bg-surface-stage"
              >
                <RiRestartLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>重新加载</span>
              </button>
            </div>
          </div>
        </div>
      </div>
    )
  }
}
