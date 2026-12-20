import {
  RiBookOpenLine,
  RiBriefcase4Line,
  RiCheckLine,
  RiFileCopyLine,
  RiMacbookLine,
  RiSlackLine,
  RiTeamLine,
  RiTerminalLine,
  type RemixiconComponentType,
} from '@remixicon/react'
import { useCallback, useEffect, useId, useRef, useState, type ReactNode } from 'react'
import { copyWithToast } from '../lib/clipboard'
import { cn } from '../lib/cn'
import { usePageChrome } from './HeaderSlotContext'
import { MossTooltip } from './larry-ui'

export type GatedCapability = 'host_mode' | 'slack'
export type GatedFeature = 'work' | 'memory' | 'team'

export interface CapabilityGateProps {
  capability: GatedCapability
  feature: GatedFeature
  /** Optional header center slot forwarded when `manageChrome` is enabled. */
  headerCenter?: ReactNode
  /** Set true on wrapper pages that delegate `usePageChrome` to child views. */
  manageChrome?: boolean
  className?: string
}

interface GateCopySpec {
  title: string
  benefit: string
  guiStep: string
  cliCommand: string
  cliLabel: string
  icon: RemixiconComponentType
  accentVar: string
}

function resolveGateSpec(capability: GatedCapability, feature: GatedFeature): GateCopySpec {
  if (capability === 'slack') {
    return {
      title: '接入 Slack 后查看同事与群聊',
      benefit: '连接工作区 Slack，集中同步同事画像、时区状态与群聊协作权限。',
      guiStep: '连接 Slack 工作区',
      cliCommand: 'cc-moss slack setup',
      cliLabel: '初始化 Slack 连接',
      icon: RiSlackLine,
      accentVar: 'var(--status-info)',
    }
  }

  if (feature === 'work') {
    return {
      title: '开启主人模式后可用',
      benefit: '推进看板任务，自动沉淀每日交付成品与资料空间。',
      guiStep: '切换为主人模式',
      cliCommand: 'cc-moss config set moss.mode host',
      cliLabel: '切换为主人模式',
      icon: RiBriefcase4Line,
      accentVar: 'var(--brand-accent)',
    }
  }

  if (feature === 'memory') {
    return {
      title: '开启主人模式后可用',
      benefit: '沉淀你的长期偏好与工作记忆，让每次协作更贴合你的表达节奏。',
      guiStep: '切换为主人模式',
      cliCommand: 'cc-moss config set moss.mode host',
      cliLabel: '切换为主人模式',
      icon: RiBookOpenLine,
      accentVar: 'var(--brand-accent)',
    }
  }

  return {
    title: '开启主人模式后查看伙伴',
    benefit: '开启主人模式并接入工作区，即可查看同事名片与群聊权限编排。',
    guiStep: '切换为主人模式',
    cliCommand: 'cc-moss config set moss.mode host',
    cliLabel: '切换为主人模式',
    icon: RiTeamLine,
    accentVar: 'var(--brand-accent)',
  }
}

function CapabilityGateChrome({ headerCenter }: Readonly<{ headerCenter?: ReactNode }>) {
  usePageChrome({
    center: headerCenter,
    right: undefined,
    layoutMode: 'scroll',
    contentMaxWidth: 'full',
    contentPadding: 'comfortable',
  })
  return null
}

function OrbitalGateEmblem({
  icon: Icon,
  accentVar,
}: Readonly<{
  icon: RemixiconComponentType
  accentVar: string
}>) {
  const uid = useId().replaceAll(':', '')
  const auraId = `cap-gate-aura-${uid}`

  return (
    <div
      aria-hidden="true"
      className="relative flex size-[88px] shrink-0 items-center justify-center select-none"
    >
      <svg
        width={88}
        height={88}
        viewBox="0 0 88 88"
        className="size-full overflow-visible"
      >
        <defs>
          <radialGradient id={auraId} cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor={accentVar} stopOpacity="0.2" />
            <stop offset="68%" stopColor={accentVar} stopOpacity="0.05" />
            <stop offset="100%" stopColor={accentVar} stopOpacity="0" />
          </radialGradient>
        </defs>

        <circle
          cx={44}
          cy={44}
          r={40}
          fill={`url(#${auraId})`}
          className="larry-core-aura motion-reduce:animate-none"
        />

        <g className="larry-orbit-cw motion-reduce:animate-none">
          <circle cx={44} cy={44} r={39} fill="transparent" />
          <circle
            cx={44}
            cy={44}
            r={38.5}
            fill="none"
            stroke={accentVar}
            strokeOpacity={0.34}
            strokeWidth={1.15}
            strokeDasharray="3.5 5"
          />
        </g>

        <g className="larry-orbit-ccw motion-reduce:animate-none">
          <circle cx={44} cy={44} r={31} fill="transparent" />
          <circle
            cx={44}
            cy={44}
            r={30.5}
            fill="none"
            stroke={accentVar}
            strokeOpacity={0.5}
            strokeWidth={1.35}
            strokeLinecap="round"
            strokeDasharray="32 54 14 92"
          />
          <circle cx={44} cy={13.5} r={2.1} fill={accentVar} fillOpacity={0.85} />
        </g>
      </svg>

      <span className="pointer-events-none absolute top-1/2 left-1/2 flex size-12 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-2xl border border-border bg-card text-foreground shadow-[var(--shadow-sm)]">
        <Icon className="size-5.5 text-primary" aria-hidden="true" />
      </span>
    </div>
  )
}

/**
 * Single-screen onboarding empty state for capability-gated modules.
 * Restrained single focal composition: orbital icon emblem, clear title,
 * 1-line benefit, and a compact 2-step unlock cue with copyable CLI command.
 */
export function CapabilityGate({
  capability,
  feature,
  headerCenter,
  manageChrome = false,
  className,
}: Readonly<CapabilityGateProps>) {
  const spec = resolveGateSpec(capability, feature)
  const [copied, setCopied] = useState(false)
  const timerRef = useRef<number | null>(null)

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current)
      }
    }
  }, [])

  const handleCopyCommand = useCallback(async () => {
    const ok = await copyWithToast(spec.cliCommand, '解锁命令', {
      detail: spec.cliCommand,
    })
    if (ok) {
      setCopied(true)
      if (timerRef.current !== null) window.clearTimeout(timerRef.current)
      timerRef.current = window.setTimeout(() => setCopied(false), 1800)
    }
  }, [spec.cliCommand])

  return (
    <>
      {manageChrome && <CapabilityGateChrome headerCenter={headerCenter} />}
      <section
        aria-label={spec.title}
        data-slot="capability-gate"
        data-capability={capability}
        data-feature={feature}
        className={cn(
          'flex min-h-[420px] flex-1 flex-col items-center justify-center px-4 py-12 text-center',
          className,
        )}
      >
        <div className="flex w-full max-w-[400px] flex-col items-center">
          <OrbitalGateEmblem icon={spec.icon} accentVar={spec.accentVar} />

          <h2 className="m-0 mt-5 font-brand text-[19px] leading-snug font-bold tracking-[-0.02em] text-foreground">
            {spec.title}
          </h2>

          <p className="m-0 mt-2 max-w-[348px] text-xs leading-relaxed text-muted-foreground">
            {spec.benefit}
          </p>

          {/* Compact 2-step unlock cue (single hairline-divided panel, zero nested card bloat) */}
          <div className="mt-6 w-full divide-y divide-border/75 overflow-hidden rounded-[var(--r-panel)] border border-border bg-card text-left shadow-[var(--shadow-card)]">
            <div className="flex items-center gap-3 px-4 py-3 text-xs">
              <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-lg border border-border bg-surface-stage text-muted-foreground">
                <RiMacbookLine className="size-4" aria-hidden="true" />
              </span>
              <div className="min-w-0 flex-1 leading-snug text-muted-foreground">
                <span>在状态栏打开 </span>
                <strong className="font-semibold text-foreground">cc-moss › 设置</strong>
                <span>，{spec.guiStep}</span>
              </div>
            </div>

            <div className="flex items-center justify-between gap-2.5 px-4 py-3 text-xs">
              <div className="flex min-w-0 flex-1 items-center gap-3">
                <span className="inline-flex size-7 shrink-0 items-center justify-center rounded-lg border border-border bg-surface-stage text-muted-foreground">
                  <RiTerminalLine className="size-4" aria-hidden="true" />
                </span>
                <code className="min-w-0 flex-1 truncate font-mono text-xs font-medium text-foreground">
                  {spec.cliCommand}
                </code>
              </div>

              <MossTooltip content={copied ? '已复制命令' : `复制命令 · ${spec.cliLabel}`}>
                <button
                  type="button"
                  data-slot="capability-gate-copy-btn"
                  aria-label={`复制命令 ${spec.cliCommand}`}
                  onClick={() => void handleCopyCommand()}
                  className={cn(
                    'inline-flex h-7.5 shrink-0 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border px-2.5 text-xs font-semibold transition-[background-color,border-color,color,transform] duration-150 ease-out enabled:active:scale-[0.96] motion-reduce:active:scale-100',
                    copied
                      ? 'border-moss-border bg-moss-soft text-moss-ink'
                      : 'border-border bg-surface-stage text-foreground hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink',
                  )}
                >
                  {copied ? (
                    <>
                      <RiCheckLine className="size-3.5 shrink-0" aria-hidden="true" />
                      <span>已复制</span>
                    </>
                  ) : (
                    <>
                      <RiFileCopyLine className="size-3.5 shrink-0" aria-hidden="true" />
                      <span>复制</span>
                    </>
                  )}
                </button>
              </MossTooltip>
            </div>
          </div>
        </div>
      </section>
    </>
  )
}
