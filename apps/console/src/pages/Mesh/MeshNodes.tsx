import {
  RiBuilding2Line,
  RiGlobalLine,
  RiHome4Line,
  RiInboxArchiveLine,
  RiLock2Line,
  RiMacbookLine,
  RiMoonClearLine,
  RiServerLine,
  RiShieldCheckLine,
  RiSparkling2Line,
} from '@remixicon/react'
import {
  BaseEdge,
  EdgeLabelRenderer,
  getBezierPath,
  Handle,
  Position,
  type EdgeProps,
  type EdgeTypes,
  type NodeProps,
  type NodeTypes,
} from '@xyflow/react'
import { memo, type CSSProperties, type ReactNode } from 'react'
import { MossTooltip, StatusPill } from '../../components/larry-ui'
import {
  extractPeerCardTelemetry,
  formatZoneReadinessLabel,
  resolvePeerLinkMeta,
  resolveReadinessLabel,
  type MeshIsolationWallNodeData,
  type MeshLinkEdgeData,
  type MeshLinkEdgeTone,
  type MeshLocalNodeData,
  type MeshPeerNodeData,
  type MeshZoneIconKind,
  type MeshZoneNodeData,
  type MeshZoneTone,
} from './meshLayout'

export function renderZoneIcon(kind: MeshZoneIconKind, className = 'size-3.5'): ReactNode {
  if (kind === 'home') return <RiHome4Line className={className} aria-hidden="true" />
  if (kind === 'office') return <RiBuilding2Line className={className} aria-hidden="true" />
  return <RiGlobalLine className={className} aria-hidden="true" />
}

const ZONE_CONTAINER_STYLE: Record<MeshZoneTone, CSSProperties> = {
  warm: {
    backgroundColor: 'var(--squad-amber-surface)',
    borderColor: 'var(--squad-amber-border)',
  },
  indigo: {
    backgroundColor: 'var(--squad-indigo-surface)',
    borderColor: 'var(--squad-indigo-border)',
  },
  teal: {
    backgroundColor: 'var(--squad-teal-surface)',
    borderColor: 'var(--squad-teal-border)',
  },
  violet: {
    backgroundColor: 'var(--squad-violet-surface)',
    borderColor: 'var(--squad-violet-border)',
  },
  sky: {
    backgroundColor: 'var(--squad-sky-surface)',
    borderColor: 'var(--squad-sky-border)',
  },
  neutral: {
    backgroundColor: 'color-mix(in oklab, var(--muted) 42%, var(--surface-stage))',
    borderColor: 'var(--border)',
  },
}

const ZONE_TITLE_STYLE: Record<MeshZoneTone, CSSProperties> = {
  warm: { color: 'var(--squad-amber-ink)' },
  indigo: { color: 'var(--squad-indigo-ink)' },
  teal: { color: 'var(--squad-teal-ink)' },
  violet: { color: 'var(--squad-violet-ink)' },
  sky: { color: 'var(--squad-sky-ink)' },
  neutral: { color: 'var(--muted-foreground)' },
}

const PEER_ICON_BOX_CLASS: Record<'moss' | 'indigo' | 'amber' | 'neutral', string> = {
  moss: 'border-moss-border bg-moss-soft text-moss-ink',
  indigo: 'border-indigo-border bg-indigo-soft text-indigo-ink',
  amber: 'border-amber-border bg-amber-soft text-amber-ink',
  neutral: 'border-border bg-surface-stage text-muted-foreground',
}

const PEER_STATUS_DOT_CLASS: Record<'moss' | 'indigo' | 'amber' | 'neutral', string> = {
  moss: 'bg-moss',
  indigo: 'bg-indigo',
  amber: 'bg-amber',
  neutral: 'bg-subtle',
}

const PEER_STATUS_TEXT_CLASS: Record<'moss' | 'indigo' | 'amber' | 'neutral', string> = {
  moss: 'text-moss-ink',
  indigo: 'text-indigo-ink',
  amber: 'text-amber-ink',
  neutral: 'text-muted-foreground',
}

export const MeshLocalNode = memo(function MeshLocalNode({
  data,
  selected,
}: NodeProps & { data: MeshLocalNodeData }) {
  const isRouter = data.role === 'router'
  const isListening = isRouter && Boolean(data.listenAddr || data.udsActive)
  const isReady = data.localNodeState === 'ready'
  const readinessLabel = resolveReadinessLabel(data.localNodeState)

  return (
    <div
      data-slot="mesh-local-node"
      className={[
        'w-[268px] cursor-pointer rounded-[var(--r-panel)] border bg-card/95 px-3.5 py-3 shadow-[var(--shadow-card)] backdrop-blur-sm transition-[border-color,box-shadow,transform] duration-150 ease-out active:scale-[0.98] motion-reduce:transition-none motion-reduce:active:scale-100',
        selected
          ? 'border-primary ring-2 ring-primary/25 shadow-[var(--shadow-hover)]'
          : isRouter
            ? 'border-indigo-border hover:border-indigo hover:shadow-[var(--shadow-hover)]'
            : 'border-primary-border hover:border-primary hover:shadow-[var(--shadow-hover)]',
      ].join(' ')}
    >
      <Handle type="source" position={Position.Top} id="top" />
      <Handle type="source" position={Position.Bottom} id="bottom" />
      <Handle type="source" position={Position.Left} id="left" />
      <Handle type="source" position={Position.Right} id="right" />

      <div className="flex items-start gap-3">
        <div className="relative shrink-0">
          <span
            className={[
              'inline-flex size-10 items-center justify-center rounded-xl border',
              isRouter
                ? 'border-indigo-border bg-indigo-soft text-indigo-ink'
                : 'border-primary-border bg-primary-soft text-primary-ink',
            ].join(' ')}
          >
            {isRouter ? (
              <RiServerLine className="size-5" aria-hidden="true" />
            ) : (
              <RiMacbookLine className="size-5" aria-hidden="true" />
            )}
          </span>
          <span className="absolute -right-0.5 -bottom-0.5 flex size-3 items-center justify-center">
            {isReady && (
              <span
                aria-hidden="true"
                className="larry-dot-ping absolute inline-flex size-full rounded-full bg-moss opacity-60 motion-reduce:animate-none"
              />
            )}
            <span
              aria-label={`本机状态：${readinessLabel}`}
              className={[
                'relative inline-flex size-2.5 rounded-full border-[1.5px] border-card',
                isReady
                  ? 'bg-moss'
                  : data.localNodeState === 'sleeping'
                    ? 'bg-indigo'
                    : 'bg-amber',
              ].join(' ')}
            />
          </span>
        </div>

        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-1.5">
            <span className="truncate font-brand text-[14px] font-bold tracking-[-0.02em] text-foreground">
              {data.deviceId}
            </span>
            <span className="shrink-0 rounded-full border border-border bg-surface-stage px-1.5 py-0.5 text-xs leading-none font-medium text-muted-foreground">
              本机
            </span>
          </div>

          <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
            <StatusPill tone={isRouter ? 'indigo' : 'primary'} size="xs">
              {isRouter ? '常驻中枢' : '便携主控'}
            </StatusPill>

            {isRouter ? (
              <StatusPill tone={isListening ? 'moss' : 'neutral'} size="xs" dot pulse={isListening}>
                {isListening ? '监听中' : '待命'}
              </StatusPill>
            ) : (
              <StatusPill tone="moss" size="xs">
                <RiShieldCheckLine className="size-3 shrink-0" aria-hidden="true" />
                <span>0 入站端口</span>
              </StatusPill>
            )}
          </div>
        </div>
      </div>

      {(!isReady || data.zoneLabel) && (
        <div className="mt-2.5 flex items-center justify-between gap-2 border-t border-border/75 pt-2 text-xs text-muted-foreground">
          {data.zoneLabel && data.zoneIconKind ? (
            <span className="inline-flex min-w-0 items-center gap-1 truncate">
              {renderZoneIcon(data.zoneIconKind, 'size-3.5 shrink-0')}
              <span className="truncate">{data.zoneLabel}</span>
            </span>
          ) : (
            <span className="text-muted-foreground">节点状态</span>
          )}
          {!isReady && (
            <StatusPill
              tone={data.localNodeState === 'sleeping' ? 'indigo' : 'amber'}
              size="xs"
              dot
            >
              {readinessLabel}
            </StatusPill>
          )}
        </div>
      )}
    </div>
  )
})

export const MeshPeerNode = memo(function MeshPeerNode({
  data,
  selected,
}: NodeProps & { data: MeshPeerNodeData }) {
  const { peer } = data
  const linkMeta = resolvePeerLinkMeta(peer)
  const isRouter = peer.role_hint === 'router'
  const isSleeping = peer.state === 'ws_sleeping'
  const isStandby = peer.state === 'standby'
  const hasOutbox = peer.outbox_depth > 0
  const cardTelemetry = extractPeerCardTelemetry(peer.telemetry)

  return (
    <div
      data-slot="mesh-peer-node"
      data-peer={peer.peer}
      data-state={peer.state}
      className={[
        'w-[252px] cursor-pointer rounded-[var(--r-card)] border bg-card px-3.5 py-2.5 shadow-[var(--shadow-card)] transition-[border-color,box-shadow,transform] duration-150 ease-out active:scale-[0.98] motion-reduce:transition-none motion-reduce:active:scale-100',
        selected
          ? 'border-primary ring-2 ring-primary/25 shadow-[var(--shadow-hover)]'
          : isStandby
            ? 'border-dashed border-indigo-border/90 hover:border-indigo hover:shadow-[var(--shadow-hover)]'
            : hasOutbox
              ? 'border-amber-border hover:border-amber hover:shadow-[var(--shadow-hover)]'
              : 'border-border hover:border-primary-border hover:shadow-[var(--shadow-hover)]',
      ].join(' ')}
    >
      <Handle type="target" position={Position.Top} id="top" />
      <Handle type="target" position={Position.Bottom} id="bottom" />
      <Handle type="target" position={Position.Left} id="left" />
      <Handle type="target" position={Position.Right} id="right" />
      <Handle type="source" position={Position.Top} id="top" />
      <Handle type="source" position={Position.Bottom} id="bottom" />
      <Handle type="source" position={Position.Left} id="left" />
      <Handle type="source" position={Position.Right} id="right" />

      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2.5">
          <span
            className={[
              'inline-flex size-9 shrink-0 items-center justify-center rounded-[10px] border',
              PEER_ICON_BOX_CLASS[linkMeta.tone],
            ].join(' ')}
          >
            {isRouter ? (
              <RiServerLine className="size-4" aria-hidden="true" />
            ) : (
              <RiMacbookLine className="size-4" aria-hidden="true" />
            )}
          </span>

          <div className="min-w-0">
            <div className="flex items-center gap-1.5">
              <span className="truncate text-[13.5px] font-semibold text-foreground">
                {peer.peer}
              </span>
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-1">
              {peer.is_primary_hub && (
                <StatusPill tone="primary" size="xs">
                  主中枢
                </StatusPill>
              )}
              {!peer.is_primary_hub && isStandby && (
                <StatusPill tone="indigo" size="xs">
                  热备
                </StatusPill>
              )}
              {!peer.is_primary_hub && !isStandby && (
                <span className="text-xs text-muted-foreground">
                  {isRouter ? '中枢节点' : '边缘设备'}
                </span>
              )}
            </div>
          </div>
        </div>

        {peer.psk_configured && (
          <MossTooltip content="端到端密钥已配对">
            <span
              aria-label="已加密"
              className="mt-0.5 inline-flex size-6 shrink-0 items-center justify-center rounded-md border border-moss-border/70 bg-moss-soft/75 text-moss-ink"
            >
              <RiLock2Line className="size-3.5" aria-hidden="true" />
            </span>
          </MossTooltip>
        )}
      </div>

      {cardTelemetry && (
        <div
          data-slot="mesh-peer-telemetry-line"
          className="mt-2 flex items-center justify-between gap-2 text-xs leading-4 text-muted-foreground"
        >
          {cardTelemetry.mossName ? (
            <span className="inline-flex min-w-0 items-center gap-1">
              <RiSparkling2Line
                className={[
                  'size-3 shrink-0',
                  cardTelemetry.isHostMode ? 'text-primary-ink' : 'text-muted-foreground',
                ].join(' ')}
                aria-hidden="true"
              />
              <span className="truncate font-medium text-foreground/85">
                {cardTelemetry.mossName}
              </span>
            </span>
          ) : cardTelemetry.sessionsLabel ? (
            <span className="truncate font-mono tabular-nums">{cardTelemetry.sessionsLabel}</span>
          ) : (
            <span className="truncate font-mono tabular-nums">{cardTelemetry.versionLabel}</span>
          )}

          {(cardTelemetry.mossName
            ? Boolean(cardTelemetry.sessionsLabel || cardTelemetry.versionLabel)
            : Boolean(cardTelemetry.sessionsLabel && cardTelemetry.versionLabel)) && (
            <span className="flex shrink-0 items-center gap-1 font-mono tabular-nums">
              {cardTelemetry.mossName && cardTelemetry.sessionsLabel && (
                <span>{cardTelemetry.sessionsLabel}</span>
              )}
              {cardTelemetry.mossName &&
                cardTelemetry.sessionsLabel &&
                cardTelemetry.versionLabel && <span aria-hidden="true">·</span>}
              {cardTelemetry.versionLabel && <span>{cardTelemetry.versionLabel}</span>}
            </span>
          )}
        </div>
      )}

      <div
        className={[
          'flex items-center justify-between gap-2 border-t border-border/75 pt-2 text-xs',
          cardTelemetry ? 'mt-2' : 'mt-2.5',
        ].join(' ')}
      >
        <span
          className={[
            'inline-flex min-w-0 items-center gap-1.5 font-medium',
            PEER_STATUS_TEXT_CLASS[linkMeta.tone],
          ].join(' ')}
        >
          {isSleeping ? (
            <RiMoonClearLine className="size-3.5 shrink-0" aria-hidden="true" />
          ) : (
            <span
              aria-hidden="true"
              className={[
                'size-2 shrink-0 rounded-full',
                PEER_STATUS_DOT_CLASS[linkMeta.tone],
                linkMeta.pulse && 'dot-live motion-reduce:animate-none',
              ]
                .filter(Boolean)
                .join(' ')}
            />
          )}
          <span className="truncate">{linkMeta.shortLabel}</span>
        </span>

        <div className="flex shrink-0 items-center gap-1.5">
          {hasOutbox && (
            <span
              data-slot="mesh-peer-outbox-badge"
              className="inline-flex items-center gap-1 rounded-full border border-amber-border bg-amber-soft px-2 py-0.5 font-mono text-xs font-semibold text-amber-ink tabular-nums"
            >
              <span
                aria-hidden="true"
                className="dot-live size-1.5 rounded-full bg-amber motion-reduce:animate-none"
              />
              <RiInboxArchiveLine className="size-3 shrink-0" aria-hidden="true" />
              <span>{peer.outbox_depth} 条待发</span>
            </span>
          )}
          {typeof peer.rtt_ms === 'number' && !hasOutbox && (
            <span className="rounded-full border border-border bg-surface-stage px-2 py-0.5 font-mono text-xs font-medium text-foreground tabular-nums">
              {peer.rtt_ms}ms
            </span>
          )}
          {typeof peer.rtt_ms === 'number' && hasOutbox && (
            <span className="font-mono text-xs text-muted-foreground tabular-nums">
              {peer.rtt_ms}ms
            </span>
          )}
        </div>
      </div>
    </div>
  )
})

export const MeshZoneNode = memo(function MeshZoneNode({
  data,
}: NodeProps & { data: MeshZoneNodeData }) {
  return (
    <div
      data-slot="mesh-zone-node"
      data-zone={data.zoneKey}
      style={ZONE_CONTAINER_STYLE[data.tone]}
      className="pointer-events-none flex size-full flex-col rounded-[20px] border border-dashed"
    >
      <div className="flex items-center justify-between gap-2 px-4 pt-3.5 pb-1.5">
        <div
          style={ZONE_TITLE_STYLE[data.tone]}
          className="flex min-w-0 items-center gap-1.5 text-[13px] font-semibold"
        >
          {renderZoneIcon(data.iconKind, 'size-4 shrink-0')}
          <span className="truncate">{data.displayName}</span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {data.allowIntraZoneFailover && data.hubCount >= 2 && (
            <span className="rounded-full border border-border/80 bg-card/85 px-2 py-0.5 text-xs font-medium text-muted-foreground">
              区内热备
            </span>
          )}
          <span
            data-slot="mesh-zone-status-pill"
            className="rounded-full border border-border/80 bg-card/85 px-2 py-0.5 font-mono text-xs font-medium text-muted-foreground tabular-nums"
          >
            {formatZoneReadinessLabel(data)}
          </span>
        </div>
      </div>
    </div>
  )
})

export const MeshIsolationWallNode = memo(function MeshIsolationWallNode({
  data,
}: NodeProps & { data: MeshIsolationWallNodeData }) {
  return (
    <div
      data-slot="mesh-isolation-wall"
      style={{ height: data.height }}
      className="pointer-events-none flex w-[120px] flex-col items-center justify-center py-3 select-none"
    >
      <span
        aria-hidden="true"
        className="w-0 flex-1 border-l-[1.5px] border-dashed border-border-control/85"
      />
      <MossTooltip content="个人与工作网络严格隔离，仅由本机分别直连，互不转发">
        <span
          tabIndex={0}
          aria-label={`网络隔离：${data.leftZoneLabel}与${data.rightZoneLabel}互不转发`}
          className="pointer-events-auto my-2.5 inline-flex cursor-default items-center gap-1.5 rounded-full border border-border-control bg-card/95 px-2.5 py-1 text-xs font-semibold text-muted-foreground shadow-[var(--shadow-sm)] backdrop-blur-sm outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
        >
          <RiLock2Line className="size-3.5 shrink-0 text-foreground" aria-hidden="true" />
          <span className="whitespace-nowrap">网络隔离</span>
        </span>
      </MossTooltip>
      <span
        aria-hidden="true"
        className="w-0 flex-1 border-l-[1.5px] border-dashed border-border-control/85"
      />
    </div>
  )
})

const EDGE_STROKE_COLOR: Record<MeshLinkEdgeTone, string> = {
  ok: 'var(--status-ok)',
  indigo: 'var(--indigo)',
  standby: 'var(--indigo)',
  sleeping: 'var(--indigo)',
  warn: 'var(--status-warn)',
  slate: 'var(--status-slate)',
}

const EDGE_PILL_CLASS: Record<MeshLinkEdgeTone, string> = {
  ok: 'border-moss-border bg-card/95 text-moss-ink',
  indigo: 'border-indigo-border bg-card/95 text-indigo-ink',
  standby: 'border-indigo-border/80 bg-card/95 text-indigo-ink',
  sleeping: 'border-indigo-border/80 bg-indigo-soft/90 text-indigo-ink',
  warn: 'border-amber-border bg-amber-soft/95 text-amber-ink',
  slate: 'border-border bg-card/95 text-muted-foreground',
}

export const MeshLinkEdge = memo(function MeshLinkEdge({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  data,
}: EdgeProps & { data?: MeshLinkEdgeData }) {
  const [edgePath, labelX, labelY] = getBezierPath({
    sourceX,
    sourceY,
    sourcePosition,
    targetX,
    targetY,
    targetPosition,
    curvature: 0.28,
  })

  const tone: MeshLinkEdgeTone = data?.tone ?? 'ok'
  const stroke = EDGE_STROKE_COLOR[tone]
  const dashed = data?.dashed ?? false
  const animatedFlow = data?.animatedFlow ?? false
  const isBackbone = data?.kind === 'backbone_ws'
  const baseStrokeWidth = isBackbone ? 2.4 : dashed ? 1.75 : 2

  return (
    <>
      <BaseEdge
        id={id}
        path={edgePath}
        style={{
          stroke,
          strokeWidth: baseStrokeWidth,
          strokeDasharray: dashed ? '6 5' : undefined,
          strokeOpacity: dashed ? 0.72 : 0.85,
        }}
      />

      {animatedFlow && (
        <path
          d={edgePath}
          fill="none"
          stroke="var(--card)"
          strokeOpacity={0.78}
          strokeWidth={isBackbone ? 2.2 : 1.8}
          strokeLinecap="round"
          strokeDasharray="5 11"
          className="mesh-edge-flow pointer-events-none motion-reduce:animate-none"
        />
      )}

      {data?.label && (
        <EdgeLabelRenderer>
          <div
            data-slot="mesh-edge-label"
            style={{
              transform: `translate(-50%, -50%) translate(${Math.round(labelX)}px, ${Math.round(labelY)}px)`,
            }}
            className={[
              'nodrag nopan pointer-events-none absolute rounded-full border px-2 py-0.5 font-mono text-xs leading-4 font-semibold whitespace-nowrap tabular-nums shadow-[var(--shadow-sm)]',
              EDGE_PILL_CLASS[tone],
            ].join(' ')}
          >
            {data.label}
          </div>
        </EdgeLabelRenderer>
      )}
    </>
  )
})

export const MESH_NODE_TYPES: NodeTypes = {
  meshLocal: MeshLocalNode as NodeTypes[string],
  meshPeer: MeshPeerNode as NodeTypes[string],
  meshZone: MeshZoneNode as NodeTypes[string],
  meshIsolationWall: MeshIsolationWallNode as NodeTypes[string],
}

export const MESH_EDGE_TYPES: EdgeTypes = {
  meshLink: MeshLinkEdge as EdgeTypes[string],
}
