import { RiRestartLine } from '@remixicon/react'
import { Component, type ErrorInfo, type ReactNode } from 'react'
import { reportClientEvent, sanitizeErrorReason } from '../lib/telemetry'
import { ConsoleErrorState } from './larry-ui/ConsoleErrorState'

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
 * never white-screens the entire console, rendering the unified leak-proof larry-ui ErrorState.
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
    const compact = Boolean(this.props.compact)

    return (
      <div data-slot="error-boundary-fallback" className="flex w-full flex-1 flex-col">
        <ConsoleErrorState
          variant={compact ? 'container' : 'page'}
          title={title}
          error={error}
          hint={this.props.description}
          retryLabel="重试"
          onRetry={this.handleRetry}
          secondaryAction={
            compact ? undefined : (
              <button
                type="button"
                onClick={this.handleReloadPage}
                className="console-btn-outline inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control)] px-3.5 text-xs font-medium transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100"
              >
                <RiRestartLine className="size-3.5 text-muted-foreground" aria-hidden="true" />
                <span>重新加载</span>
              </button>
            )
          }
        />
      </div>
    )
  }
}
