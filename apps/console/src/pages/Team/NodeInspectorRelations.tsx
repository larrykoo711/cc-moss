import {
  RiAddLine,
  RiArrowDownLine,
  RiArrowLeftRightLine,
  RiDeleteBin6Line,
} from '@remixicon/react'
import { AgentIcon } from '../../components/AgentIcon'
import { PopConfirm, StatusPill } from '../../components/larry-ui'
import { cn } from '../../lib/cn'
import type { TeamPeerLink, TeamSessionNode } from '../../lib/types'
import { sessionStatusMeta } from './sessionStatus'
import { SessionPicker, type SessionPickerOption } from './TeamPickers'
import { sessionNodeId } from './topologyLayout'

export interface PeerLinkEntry {
  peerSlotId: string
  link: TeamPeerLink
  peer: TeamSessionNode | null
}

export interface NodeInspectorRelationsProps {
  session: TeamSessionNode
  peerEntries: readonly PeerLinkEntry[]
  siblingPeers: readonly TeamSessionNode[]
  availablePeerOptions: readonly SessionPickerOption[]
  directSubordinates: readonly TeamSessionNode[]
  newPeerSlot: string
  newPeerNote: string
  mutating: boolean
  onNewPeerSlotChange: (val: string) => void
  onNewPeerNoteChange: (val: string) => void
  onSelectNode: (nodeId: string) => void
  onAddLink: (payload: {
    from_slot_id: string
    to_slot_id: string
    kind?: 'peer' | 'collaborates_with'
    note?: string | null
  }) => Promise<boolean>
  onRemoveLink: (fromSlotId: string, toSlotId: string) => Promise<void>
}

export function NodeInspectorRelations({
  session,
  peerEntries,
  siblingPeers,
  availablePeerOptions,
  directSubordinates,
  newPeerSlot,
  newPeerNote,
  mutating,
  onNewPeerSlotChange,
  onNewPeerNoteChange,
  onSelectNode,
  onAddLink,
  onRemoveLink,
}: Readonly<NodeInspectorRelationsProps>) {
  return (
    <>
      {/* Peer Collaborators */}
      <section className="space-y-2.5 rounded-[var(--r-card)] border border-border bg-card p-3.5">
        <div className="flex items-center justify-between gap-2">
          <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
            <RiArrowLeftRightLine className="size-3.5 text-indigo" aria-hidden="true" />
            <span>平级协作者 ({peerEntries.length + siblingPeers.length})</span>
          </h3>
        </div>

        {peerEntries.length === 0 && siblingPeers.length === 0 ? (
          <p className="m-0 text-xs text-muted-foreground">暂无平级协作关系。</p>
        ) : (
          <div className="space-y-1.5">
            {peerEntries.map(({ peerSlotId, link, peer }) => {
              if (!peer) return null
              const peerStatus = sessionStatusMeta(peer)
              return (
                <div
                  key={`${link.from_slot_id}:${link.to_slot_id}`}
                  className={cn(
                    'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2',
                    !peerStatus.live && 'opacity-70',
                  )}
                >
                  <button
                    type="button"
                    onClick={() => onSelectNode(sessionNodeId(peerSlotId))}
                    className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left transition-colors hover:text-primary-ink"
                  >
                    <AgentIcon agent={peer.agent} size="xs" showTooltip={false} />
                    <div className="min-w-0">
                      <div className="truncate text-xs font-semibold text-foreground">
                        {peer.name}
                      </div>
                      {link.note && (
                        <div className="truncate text-[11px] text-muted-foreground">
                          {link.note}
                        </div>
                      )}
                    </div>
                  </button>
                  <StatusPill tone={peerStatus.tone} size="xs" dot pulse={peerStatus.pulse}>
                    {peerStatus.label}
                  </StatusPill>
                  <PopConfirm
                    mask
                    destructive
                    side="left"
                    align="end"
                    title={`移除与「${peer.name}」的协作连线？`}
                    description="移除后双方将断开手动建立的协作连线（同一上级下的伙伴仍可正常互通）。"
                    confirmLabel="确认移除"
                    confirmingLabel="移除中…"
                    onConfirm={() => onRemoveLink(link.from_slot_id, link.to_slot_id)}
                    trigger={
                      <button
                        type="button"
                        aria-label={`移除与 ${peer.name} 的平级协作`}
                        disabled={mutating}
                        className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-[var(--r-micro)] text-muted-foreground transition-colors hover:bg-crimson-soft hover:text-crimson-ink disabled:cursor-not-allowed disabled:opacity-45"
                      >
                        <RiDeleteBin6Line className="size-3.5" aria-hidden="true" />
                      </button>
                    }
                  />
                </div>
              )
            })}
            {siblingPeers.map((peer) => {
              const peerStatus = sessionStatusMeta(peer)
              return (
                <div
                  key={`sibling:${peer.slot_id}`}
                  className={cn(
                    'flex items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border/75 bg-surface-stage/60 px-2.5 py-2',
                    !peerStatus.live && 'opacity-70',
                  )}
                >
                  <button
                    type="button"
                    onClick={() => onSelectNode(sessionNodeId(peer.slot_id))}
                    className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 text-left transition-colors hover:text-primary-ink"
                  >
                    <AgentIcon agent={peer.agent} size="xs" showTooltip={false} />
                    <div className="min-w-0">
                      <div className="truncate text-xs font-semibold text-foreground">
                        {peer.name}
                      </div>
                      <div className="truncate text-[11px] text-muted-foreground">
                        同一上级下自动互通{peer.team_group ? ` · ${peer.team_group}` : ''}
                      </div>
                    </div>
                  </button>
                  <StatusPill tone={peerStatus.tone} size="xs" dot pulse={peerStatus.pulse}>
                    {peerStatus.label}
                  </StatusPill>
                </div>
              )
            })}
          </div>
        )}

        {session.enrolled && availablePeerOptions.length > 0 && (
          <div className="space-y-2 border-t border-border pt-2.5">
            <div className="text-[11px] font-medium text-muted-foreground">添加平级协作</div>
            <div className="space-y-2">
              <SessionPicker
                ariaLabel="选择平级协作会话"
                value={newPeerSlot}
                onValueChange={onNewPeerSlotChange}
                options={availablePeerOptions}
                placeholder="搜索并选择平级协作者…"
                disabled={mutating}
              />
              <input
                type="text"
                aria-label="协作备注（可选）"
                value={newPeerNote}
                disabled={mutating}
                onChange={(e) => onNewPeerNoteChange(e.target.value)}
                placeholder="协作备注（可选）"
                className="h-8.5 w-full rounded-[var(--r-control)] border border-border-control bg-input-surface px-2.5 text-xs text-foreground shadow-[var(--shadow-sm)] placeholder:text-subtle focus-visible:border-primary focus-visible:ring-2 focus-visible:ring-primary/20 focus-visible:outline-none disabled:cursor-not-allowed disabled:opacity-55"
              />
            </div>
            <button
              type="button"
              disabled={!newPeerSlot || mutating}
              onClick={() => {
                if (!newPeerSlot) return
                void onAddLink({
                  from_slot_id: session.slot_id,
                  to_slot_id: newPeerSlot,
                  kind: 'collaborates_with',
                  note: newPeerNote.trim() || null,
                }).then((ok) => {
                  if (ok) {
                    onNewPeerSlotChange('')
                    onNewPeerNoteChange('')
                  }
                })
              }}
              className="inline-flex h-7.5 cursor-pointer items-center gap-1 rounded-[var(--r-control-sm)] border border-indigo-border bg-indigo-soft px-2.5 text-xs font-semibold text-indigo-ink transition-colors hover:bg-indigo hover:text-primary-foreground disabled:cursor-not-allowed disabled:opacity-45"
            >
              <RiAddLine className="size-3.5" aria-hidden="true" />
              <span>建立平级协作</span>
            </button>
          </div>
        )}
      </section>

      {/* Direct Subordinates */}
      <section className="space-y-2 rounded-[var(--r-card)] border border-border bg-card p-3.5">
        <h3 className="m-0 inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
          <RiArrowDownLine className="size-3.5 text-moss" aria-hidden="true" />
          <span>直属下级会话 ({directSubordinates.length})</span>
        </h3>
        {directSubordinates.length === 0 ? (
          <p className="m-0 text-xs text-muted-foreground">当前没有下级会话。</p>
        ) : (
          <div className="space-y-1.5">
            {directSubordinates.map((sub) => {
              const subTone = sessionStatusMeta(sub)
              return (
                <button
                  key={sub.slot_id}
                  type="button"
                  onClick={() => onSelectNode(sessionNodeId(sub.slot_id))}
                  className={cn(
                    'flex w-full cursor-pointer items-center justify-between gap-2 rounded-[var(--r-control-sm)] border border-border bg-surface-stage px-2.5 py-2 text-left transition-colors hover:border-primary-border hover:bg-primary-soft/50',
                    !subTone.live && 'opacity-70',
                  )}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <AgentIcon agent={sub.agent} size="xs" showTooltip={false} />
                    <span className="truncate text-xs font-semibold text-foreground">
                      {sub.name}
                    </span>
                    {sub.org_role && (
                      <span className="rounded-[var(--r-chip)] bg-muted px-1.5 py-0.5 text-[10px] text-muted-foreground">
                        {sub.org_role}
                      </span>
                    )}
                  </span>
                  <StatusPill tone={subTone.tone} size="xs" dot pulse={subTone.pulse}>
                    {subTone.label}
                  </StatusPill>
                </button>
              )
            })}
          </div>
        )}
      </section>
    </>
  )
}
