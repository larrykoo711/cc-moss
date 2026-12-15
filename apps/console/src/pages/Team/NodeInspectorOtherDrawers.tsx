import {
  RiArrowRightUpLine,
  RiCheckLine,
  RiFlashlightFill,
  RiHashtag,
  RiLock2Line,
  RiRobot2Line,
  RiShieldCheckLine,
  RiStarFill,
  RiTimerFlashLine,
  RiUserAddLine,
  RiUserLine,
  RiVipCrownFill,
} from '@remixicon/react'
import { AgentIcon, agentDisplayName } from '../../components/AgentIcon'
import { CcMossIcon } from '../../components/CcMossIcon'
import { DetailSheet, MossTooltip, StatusPill } from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import type {
  TeamSlackChannel,
  TeamSlackColleague,
  TeamTopologyResponse,
} from '../../lib/types'
import { sessionStatusMeta, sortSessionsByStatus } from './sessionStatus'
import {
  channelNodeId,
  colleagueNodeId,
  isSessionRecentlyActive,
  sessionNodeId,
} from './topologyLayout'

function resolveMemberRoleBadge(member: TeamSlackColleague): string {
  if (member.is_owner) return 'Owner'
  if (member.member_kind === 'agent') return 'Agent'
  return '真人'
}

export function OrphanPoolInspectorSheet({
  open,
  data,
  mutating,
  orphanCheckedIds,
  orphanShowInactive,
  onClose,
  onSelectNode,
  onToggleOrphan,
  onClearChecked,
  onToggleShowInactive,
  onConfirmSelected,
}: Readonly<{
  open: boolean
  data: TeamTopologyResponse
  mutating: boolean
  orphanCheckedIds: ReadonlySet<string>
  orphanShowInactive: boolean
  onClose: () => void
  onSelectNode: (nodeId: string) => void
  onToggleOrphan: (slotId: string) => void
  onClearChecked: () => void
  onToggleShowInactive: () => void
  onConfirmSelected: (selectedIds: string[]) => Promise<void>
}>) {
  const allOrphans = sortSessionsByStatus(data.nodes.filter((n) => !n.enrolled))
  const activeOrphans = allOrphans.filter((s) => isSessionRecentlyActive(s))
  const shownOrphans = orphanShowInactive ? allOrphans : activeOrphans
  const hiddenInactiveCount = allOrphans.length - activeOrphans.length
  const shownIds = new Set(shownOrphans.map((s) => s.slot_id))
  const selectedIds = Array.from(orphanCheckedIds).filter((id) => shownIds.has(id))

  return (
    <DetailSheet
      open={open}
      onOpenChange={(v) => !v && onClose()}
      size="detail"
      leadingIcon={
        <span className="inline-flex size-8 items-center justify-center rounded-lg border border-amber-border bg-amber-soft text-amber-ink">
          <RiUserAddLine className="size-4" aria-hidden="true" />
        </span>
      }
      eyebrow={<span>游离态 · 脱离组织管控</span>}
      title="游离待收编编队"
      badges={
        <>
          <StatusPill tone="amber" size="xs" mono>
            共 {allOrphans.length} 个游离
          </StatusPill>
          <StatusPill tone="moss" size="xs" mono>
            近 3 天活跃 {activeOrphans.length}
          </StatusPill>
        </>
      }
      footer={
        <>
          <button
            type="button"
            disabled={mutating || selectedIds.length === 0}
            onClick={() => void onConfirmSelected(selectedIds)}
            className="inline-flex h-8.5 cursor-pointer items-center gap-1.5 rounded-[var(--r-control-sm)] border border-primary bg-primary px-3.5 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary-hover disabled:cursor-not-allowed disabled:opacity-45"
          >
            <RiUserAddLine className="size-3.5" aria-hidden="true" />
            <span>
              {selectedIds.length > 0 ? `收编已选 (${selectedIds.length})` : '请先勾选会话'}
            </span>
          </button>
          {selectedIds.length > 0 && (
            <button
              type="button"
              disabled={mutating}
              onClick={onClearChecked}
              className="inline-flex h-8.5 cursor-pointer items-center rounded-[var(--r-control-sm)] border border-border bg-card px-3 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground disabled:cursor-not-allowed disabled:opacity-55"
            >
              清空勾选
            </button>
          )}
        </>
      }
    >
      <div className="rounded-[var(--r-card)] border border-dashed border-amber-border bg-amber-soft/35 p-3 text-xs text-muted-foreground">
        勾选需要纳入 <strong className="text-foreground">{data.moss_kube.name || 'Moss'}</strong>{' '}
        组织架构的会话后再执行收编；未勾选的会话将继续保持游离隔离，不会注入组织上下文。
      </div>

      {hiddenInactiveCount > 0 && (
        <div className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 text-xs">
          <span className="text-muted-foreground">
            {orphanShowInactive ? (
              <>
                已显示全部游离会话（含{' '}
                <strong className="font-mono text-foreground">{hiddenInactiveCount}</strong> 个超 3
                天不活跃）
              </>
            ) : (
              <>
                仅显示近 3 天活跃游离会话（已折叠{' '}
                <strong className="font-mono text-foreground">{hiddenInactiveCount}</strong>{' '}
                个不活跃）
              </>
            )}
          </span>
          <button
            type="button"
            onClick={onToggleShowInactive}
            className="inline-flex shrink-0 cursor-pointer items-center rounded-full border border-border bg-card px-2.5 py-0.5 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
          >
            {orphanShowInactive ? '仅看近 3 天' : `显示全部 (${allOrphans.length})`}
          </button>
        </div>
      )}

      <section className="space-y-1.5">
        {shownOrphans.length === 0 ? (
          <div className="rounded-[var(--r-card)] border border-border bg-card p-6 text-center text-xs text-muted-foreground">
            当前筛选范围内没有游离待收编会话。
          </div>
        ) : (
          shownOrphans.map((s) => {
            const checked = orphanCheckedIds.has(s.slot_id)
            const st = sessionStatusMeta(s)
            return (
              <div
                key={s.slot_id}
                className={cn(
                  'flex items-center justify-between gap-2 rounded-[var(--r-card)] border px-2.5 py-2 transition-colors',
                  checked
                    ? 'border-primary bg-primary-soft/55'
                    : 'border-border bg-card hover:border-primary-border',
                )}
              >
                <button
                  type="button"
                  role="checkbox"
                  aria-checked={checked}
                  aria-label={`选择 ${s.name}`}
                  onClick={() => onToggleOrphan(s.slot_id)}
                  className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 rounded-[var(--r-control-sm)] px-0.5 py-0.5 text-left focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                >
                  <span
                    aria-hidden="true"
                    className={cn(
                      'inline-flex size-4 shrink-0 items-center justify-center rounded-[4px] border transition-colors',
                      checked
                        ? 'border-primary bg-primary text-primary-foreground'
                        : 'border-border-control bg-input-surface',
                    )}
                  >
                    {checked && <RiCheckLine className="size-3" aria-hidden="true" />}
                  </span>

                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                      <span className="truncate text-xs font-semibold text-foreground">
                        {s.name}
                      </span>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10.5px] text-muted-foreground">
                      {s.team_group && (
                        <span className="rounded-[var(--r-chip)] bg-muted px-1.5 py-0.2 font-mono">
                          {s.team_group}
                        </span>
                      )}
                      {s.active_tasks && s.active_tasks.cron > 0 && (
                        <span className="inline-flex items-center gap-0.5 rounded-[var(--r-chip)] bg-moss-soft px-1.5 py-0.2 font-mono text-moss-ink">
                          <RiTimerFlashLine className="size-2.5" aria-hidden="true" />
                          定时 {s.active_tasks.cron}
                        </span>
                      )}
                      {s.active_tasks && s.active_tasks.background > 0 && (
                        <span className="inline-flex items-center gap-0.5 rounded-[var(--r-chip)] bg-primary-soft px-1.5 py-0.2 font-mono text-primary-ink">
                          <RiFlashlightFill className="size-2.5" aria-hidden="true" />
                          后台 {s.active_tasks.background}
                        </span>
                      )}
                    </div>
                  </div>
                </button>

                <div className="flex shrink-0 items-center gap-1.5">
                  <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                    {st.label}
                  </StatusPill>
                  <MossTooltip content="查看单个会话详情">
                    <button
                      type="button"
                      aria-label={`查看 ${s.name} 详情`}
                      onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                      className="inline-flex size-6 cursor-pointer items-center justify-center rounded-md border border-border bg-surface-stage text-muted-foreground transition-colors hover:border-primary-border hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/35"
                    >
                      <RiArrowRightUpLine className="size-3.5" aria-hidden="true" />
                    </button>
                  </MossTooltip>
                </div>
              </div>
            )
          })
        )}
      </section>
    </DetailSheet>
  )
}

export function MossKubeInspectorSheet({
  open,
  data,
  mutating,
  mossShowDisconnected,
  onClose,
  onSelectNode,
  onEnroll,
  onToggleShowDisconnected,
}: Readonly<{
  open: boolean
  data: TeamTopologyResponse
  mutating: boolean
  mossShowDisconnected: boolean
  onClose: () => void
  onSelectNode: (nodeId: string) => void
  onEnroll: (slotId: string) => Promise<void>
  onToggleShowDisconnected: () => void
}>) {
  const allDirectReports = sortSessionsByStatus(
    data.nodes.filter((n) => n.enrolled && !n.parent_slot_id),
  )
  const allOrphans = sortSessionsByStatus(data.nodes.filter((n) => !n.enrolled))
  const disconnectedCount = data.nodes.filter((n) => !sessionStatusMeta(n).live).length
  const liveDirectReports = allDirectReports.filter((s) => sessionStatusMeta(s).live)
  const liveOrphans = allOrphans.filter((s) => sessionStatusMeta(s).live)
  const directReports = mossShowDisconnected ? allDirectReports : liveDirectReports
  const orphans = mossShowDisconnected ? allOrphans : liveOrphans
  const hiddenOrphans = allOrphans.length - liveOrphans.length

  return (
    <DetailSheet
      open={open}
      onOpenChange={(v) => !v && onClose()}
      size="detail"
      leadingIcon={<CcMossIcon className="size-8" />}
      eyebrow={<span>L1 · 本机数字人中枢</span>}
      title={data.moss_kube.name || 'Moss'}
      badges={
        <>
          <StatusPill
            tone={data.moss_kube.running ? 'moss' : 'neutral'}
            size="xs"
            dot
            pulse={data.moss_kube.running}
          >
            {data.moss_kube.running ? '在线运行' : '未运行'}
          </StatusPill>
          <StatusPill tone={data.host_mode ? 'primary' : 'neutral'} size="xs">
            {data.moss_kube.mode === 'host' ? '主人模式 (Host)' : '管家模式 (Steward)'}
          </StatusPill>
          <StatusPill tone="indigo" size="xs">
            {agentDisplayName(data.moss_kube.backend)}
          </StatusPill>
        </>
      }
    >
      <section className="grid grid-cols-3 gap-2.5">
        <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
          <div className="text-[11px] text-muted-foreground">已入编会话</div>
          <div className="mt-1 font-mono text-lg font-bold text-foreground tabular-nums">
            {data.stats.managed}
          </div>
        </div>
        <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
          <div className="text-[11px] text-muted-foreground">运行中 / 游离</div>
          <div className="mt-1 font-mono text-lg font-bold text-amber-ink tabular-nums">
            {liveOrphans.length}
            <span className="text-xs font-medium text-muted-foreground">
              {' '}
              / {data.stats.unmanaged}
            </span>
          </div>
        </div>
        <div className="rounded-[var(--r-card)] border border-border bg-card p-3">
          <div className="text-[11px] text-muted-foreground">近 3 天活跃</div>
          <div className="mt-1 font-mono text-lg font-bold text-moss-ink tabular-nums">
            {data.stats.active ?? data.stats.running}
          </div>
        </div>
      </section>

      <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-xs">
        <div className="flex items-center gap-1.5 font-semibold text-foreground">
          <RiShieldCheckLine className="size-4 text-moss" aria-hidden="true" />
          <span>安全与协同边界</span>
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-3 py-2">
          <span className="text-muted-foreground">Slack 私信策略</span>
          <StatusPill tone="amber" size="xs">
            <RiLock2Line className="size-2.5" aria-hidden="true" />
            <span>仅 Owner 私信 · 非 Owner 礼貌导流群组</span>
          </StatusPill>
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-[var(--r-control-sm)] bg-surface-stage px-3 py-2">
          <span className="text-muted-foreground">历史会话自动收编</span>
          <StatusPill tone={data.auto_enroll ? 'moss' : 'neutral'} size="xs">
            {data.auto_enroll ? '已开启' : '手动收编（默认）'}
          </StatusPill>
        </div>
      </section>

      {disconnectedCount > 0 && (
        <div className="flex items-center justify-between gap-2 rounded-[var(--r-control)] border border-border bg-surface-stage px-3 py-2 text-xs">
          <span className="text-muted-foreground">
            {mossShowDisconnected ? (
              <>
                当前展示全部会话（含{' '}
                <strong className="font-mono text-foreground">{disconnectedCount}</strong>{' '}
                个已中断/关闭）
              </>
            ) : (
              <>
                仅展示运行中会话（已隐藏{' '}
                <strong className="font-mono text-foreground">{disconnectedCount}</strong>{' '}
                个已中断/关闭）
              </>
            )}
          </span>
          <button
            type="button"
            onClick={onToggleShowDisconnected}
            className="inline-flex shrink-0 cursor-pointer items-center rounded-full border border-border bg-card px-2.5 py-0.5 text-[11px] font-medium text-foreground transition-colors hover:border-primary-border hover:bg-primary-soft hover:text-primary-ink"
          >
            {mossShowDisconnected ? '隐藏已中断' : `显示全部 (${data.nodes.length})`}
          </button>
        </div>
      )}

      <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
        <div className="flex items-center justify-between gap-2">
          <h3 className="m-0 text-xs font-semibold text-foreground">
            直属会话 ({directReports.length}
            {!mossShowDisconnected && allDirectReports.length > directReports.length
              ? ` / ${allDirectReports.length}`
              : ''}
            )
          </h3>
        </div>
        {directReports.length === 0 ? (
          <p className="m-0 text-xs text-muted-foreground">
            {allDirectReports.length > 0
              ? '直属已入编会话当前均处于中断/关闭状态。'
              : '暂无直属已入编会话。'}
          </p>
        ) : (
          <div className="space-y-1.5">
            {directReports.map((s) => {
              const st = sessionStatusMeta(s)
              return (
                <button
                  key={s.slot_id}
                  type="button"
                  onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                  className={cn(
                    'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-primary-border hover:bg-primary-soft/50',
                    !st.live && 'opacity-65',
                  )}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                    <span className="truncate text-xs font-semibold text-foreground">{s.name}</span>
                  </span>
                  <span className="flex shrink-0 items-center gap-1.5">
                    <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                      {st.label}
                    </StatusPill>
                    <RiArrowRightUpLine className="size-3.5 text-subtle" aria-hidden="true" />
                  </span>
                </button>
              )
            })}
          </div>
        )}
      </section>

      {allOrphans.length > 0 && (
        <section className="space-y-2 rounded-[var(--r-card)] border border-dashed border-amber-border bg-amber-soft/35 p-3.5">
          <div className="flex items-center justify-between gap-2">
            <h3 className="m-0 text-xs font-semibold text-amber-ink">
              游离待收编会话 ({orphans.length}
              {!mossShowDisconnected && hiddenOrphans > 0 ? ` / ${allOrphans.length}` : ''})
            </h3>
            {!mossShowDisconnected && hiddenOrphans > 0 && (
              <button
                type="button"
                onClick={onToggleShowDisconnected}
                className="cursor-pointer text-[11px] font-medium text-amber-ink underline-offset-2 hover:underline"
              >
                +{hiddenOrphans} 个已中断
              </button>
            )}
          </div>
          {orphans.length === 0 ? (
            <p className="m-0 text-xs text-muted-foreground">
              没有运行中的游离会话（其余 {hiddenOrphans} 个已中断）。
            </p>
          ) : (
            <div className="space-y-1.5">
              {orphans.map((s) => {
                const st = sessionStatusMeta(s)
                return (
                  <div
                    key={s.slot_id}
                    className={cn(
                      'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-amber-border/70 bg-card px-2.5 py-1.5',
                      !st.live && 'opacity-65',
                    )}
                  >
                    <button
                      type="button"
                      onClick={() => onSelectNode(sessionNodeId(s.slot_id))}
                      className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left"
                    >
                      <AgentIcon agent={s.agent} size="xs" showTooltip={false} />
                      <span className="truncate text-xs font-semibold text-foreground">
                        {s.name}
                      </span>
                    </button>
                    <span className="flex shrink-0 items-center gap-1.5">
                      <StatusPill tone={st.tone} size="xs" dot pulse={st.pulse}>
                        {st.label}
                      </StatusPill>
                      <button
                        type="button"
                        disabled={mutating}
                        onClick={() => void onEnroll(s.slot_id)}
                        className="inline-flex h-6.5 cursor-pointer items-center gap-1 rounded-full border border-primary-border bg-primary-soft px-2.5 text-[11px] font-semibold text-primary-ink transition-colors hover:bg-primary hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-50"
                      >
                        <RiUserAddLine className="size-3" aria-hidden="true" />
                        <span>收编</span>
                      </button>
                    </span>
                  </div>
                )
              })}
            </div>
          )}
        </section>
      )}
    </DetailSheet>
  )
}

export function OwnerInspectorSheet({
  open,
  data,
  onClose,
}: Readonly<{
  open: boolean
  data: TeamTopologyResponse
  onClose: () => void
}>) {
  return (
    <DetailSheet
      open={open}
      onOpenChange={(v) => !v && onClose()}
      size="form"
      eyebrow={<span>L0 · 最高权限与唯一审批人</span>}
      title={data.owner.name || 'Owner'}
      badges={
        <StatusPill tone="primary" size="xs">
          <RiVipCrownFill className="size-2.5" aria-hidden="true" />
          <span>Slack Owner</span>
        </StatusPill>
      }
    >
      <section className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5 text-xs">
        <div className="flex items-center justify-between">
          <span className="text-muted-foreground">Slack UID</span>
          <span className="font-mono font-semibold text-foreground">
            {data.owner.uid || '未绑定'}
          </span>
        </div>
        <div className="flex items-center justify-between">
          <span className="text-muted-foreground">私信权限</span>
          <StatusPill tone="moss" size="xs">
            唯一允许私信直连 Moss
          </StatusPill>
        </div>
        <p className="m-0 border-t border-border pt-2.5 leading-relaxed text-muted-foreground">
          Owner 私信（Plane A）享有完整透明度与 Step-Up
          审批权；其他同事私信会被自动礼貌婉拒并引导至授权群组协作。
        </p>
      </section>
    </DetailSheet>
  )
}

export function SlackChannelInspectorSheet({
  open,
  channel,
  colleagueByUid,
  onClose,
  onSelectNode,
}: Readonly<{
  open: boolean
  channel: TeamSlackChannel
  colleagueByUid: ReadonlyMap<string, TeamSlackColleague>
  onClose: () => void
  onSelectNode: (nodeId: string) => void
}>) {
  const members = channel.bound_colleague_ids
    .map((uid) => colleagueByUid.get(uid))
    .filter((c): c is TeamSlackColleague => Boolean(c))

  return (
    <DetailSheet
      open={open}
      onOpenChange={(v) => !v && onClose()}
      size="detail"
      eyebrow={
        <>
          <span>Slack 授权群组</span>
          <span>·</span>
          <span className="font-mono">{channel.channel_id}</span>
        </>
      }
      title={channel.name}
      badges={
        <>
          <StatusPill tone="indigo" size="xs">
            <RiShieldCheckLine className="size-2.5" aria-hidden="true" />
            <span>守口如瓶 · 防套话保密</span>
          </StatusPill>
          <StatusPill
            tone={channel.worker_active ? 'moss' : 'neutral'}
            size="xs"
            dot
            pulse={channel.worker_active}
          >
            {channel.worker_active ? 'Plane B 隔离温池运行中' : 'Plane B 按需待命'}
          </StatusPill>
        </>
      }
    >
      <section className="space-y-2 rounded-[var(--r-card)] border border-indigo-border/70 bg-indigo-soft/45 p-3.5 text-xs text-foreground">
        <div className="inline-flex items-center gap-1.5 font-semibold text-indigo-ink">
          <RiLock2Line className="size-3.5" aria-hidden="true" />
          <span>Plane B 双层保密防线</span>
        </div>
        <p className="m-0 leading-relaxed text-muted-foreground">
          该群组严格隔离于 Owner
          私有记忆；Prompt 层强制防套话与保密边界，代码出站层自动清洗本机绝对路径、ULID 会话槽位与内网 IP。
        </p>
      </section>

      <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
        <h3 className="m-0 text-xs font-semibold text-foreground">
          关联群组成员 ({members.length})
        </h3>
        {members.length === 0 ? (
          <p className="m-0 text-xs text-muted-foreground">暂无关联成员。</p>
        ) : (
          <div className="space-y-1.5">
            {members.map((m) => (
              <button
                key={m.uid}
                type="button"
                onClick={() => onSelectNode(m.is_owner ? 'owner' : colleagueNodeId(m.uid))}
                className="flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-indigo-border hover:bg-indigo-soft/40"
              >
                <span className="flex min-w-0 items-center gap-2">
                  {m.member_kind === 'agent' ? (
                    <RiRobot2Line className="size-3.5 text-indigo" aria-hidden="true" />
                  ) : (
                    <RiUserLine className="size-3.5 text-moss" aria-hidden="true" />
                  )}
                  <span className="truncate text-xs font-semibold text-foreground">{m.name}</span>
                </span>
                <StatusPill tone={m.member_kind === 'agent' ? 'indigo' : 'moss'} size="xs">
                  {resolveMemberRoleBadge(m)}
                </StatusPill>
              </button>
            ))}
          </div>
        )}
      </section>
    </DetailSheet>
  )
}

export function SlackColleagueInspectorSheet({
  open,
  colleague,
  channels,
  onClose,
  onSelectNode,
}: Readonly<{
  open: boolean
  colleague: TeamSlackColleague
  channels: readonly TeamSlackChannel[]
  onClose: () => void
  onSelectNode: (nodeId: string) => void
}>) {
  const isAgent = colleague.member_kind === 'agent'
  return (
    <DetailSheet
      open={open}
      onOpenChange={(v) => !v && onClose()}
      size="form"
      eyebrow={
        <>
          <span>Slack 协作成员</span>
          <span>·</span>
          <span className="font-mono">{colleague.uid}</span>
        </>
      }
      title={colleague.name}
      badges={
        <>
          <StatusPill tone={isAgent ? 'indigo' : 'moss'} size="xs">
            {isAgent ? (
              <RiRobot2Line className="size-2.5" aria-hidden="true" />
            ) : (
              <RiUserLine className="size-2.5" aria-hidden="true" />
            )}
            <span>{isAgent ? 'Agent 同事' : '真人同事'}</span>
          </StatusPill>
          {colleague.followed && (
            <StatusPill tone="amber" size="xs">
              <RiStarFill className="size-2.5" aria-hidden="true" />
              <span>已关注</span>
            </StatusPill>
          )}
          {colleague.dm_locked && (
            <StatusPill tone="amber" size="xs">
              <RiLock2Line className="size-2.5" aria-hidden="true" />
              <span>私信已锁定 · 仅群组协作</span>
            </StatusPill>
          )}
        </>
      }
    >
      <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
        <h3 className="m-0 text-xs font-semibold text-foreground">协作群组</h3>
        {colleague.channels.length === 0 ? (
          <p className="m-0 text-xs text-muted-foreground">暂未绑定群组。</p>
        ) : (
          <div className="flex flex-wrap gap-1.5">
            {colleague.channels.map((chName) => {
              const matchedCh = channels.find((c) => c.name === chName)
              return matchedCh ? (
                <button
                  key={chName}
                  type="button"
                  onClick={() => onSelectNode(channelNodeId(matchedCh.channel_id))}
                  className="inline-flex cursor-pointer items-center gap-1 rounded-full border border-indigo-border bg-indigo-soft px-2.5 py-1 text-xs font-medium text-indigo-ink transition-colors hover:bg-indigo hover:text-primary-foreground"
                >
                  <RiHashtag className="size-3" aria-hidden="true" />
                  <span>{chName.replace(/^#/, '')}</span>
                </button>
              ) : (
                <span
                  key={chName}
                  className="inline-flex items-center gap-1 rounded-full border border-border bg-surface-stage px-2.5 py-1 text-xs text-muted-foreground"
                >
                  {chName}
                </span>
              )
            })}
          </div>
        )}
      </section>
    </DetailSheet>
  )
}
