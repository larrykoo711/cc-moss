/* ---------------------------------------------------------------------------
 * Moss-Kube Embedded Web Console — Typed API Contract (SSOT)
 * Mirrors .sdd/archive/20261209-007-moss-kube-agent/notes/web-api-contract.md
 * ZERO Web approval write types by design.
 * --------------------------------------------------------------------------- */

export interface ConsoleCapabilities {
  daemon: boolean
  moss_enabled: boolean
  moss_mode: 'steward' | 'host'
  host_mode: boolean
  slack_enabled: boolean
  slack_connected: boolean
  mesh_configured: boolean
  mesh_role: 'sed' | 'router'
  agy_installed: boolean
}

export interface AuthSession {
  authenticated: boolean
  csrf_token: string
  port: number
  approval_channel: 'slack_owner_only' | string
  capabilities?: ConsoleCapabilities
}

export type AuthSessionResponse = AuthSession

export interface IdentityInfo {
  name: string
  avatar_url: string
  has_avatar: boolean
  synced_from_slack: boolean
  online: boolean
  slack_team: string
  bot_user_id: string
  capabilities?: ConsoleCapabilities
}

/* ── 01 Overview ──────────────────────────────────────────────────────── */

type VerdictLevel = 'ok' | 'warn' | 'critical'
export type SignalHealth = 'ok' | 'warn' | 'err' | 'off'

export interface OverviewSignal {
  id: string
  name: string
  health: SignalHealth
  time: string
  summary: string
  badge: string | null
  target_hub: 'tasks' | 'audit' | 'mesh'
}

interface OverviewTrendPoint {
  day: string
  done: number
  channel: number
  blocked: number
}

export interface OverviewClone {
  slot: string
  agent: 'agy' | 'claude' | 'channel' | string
  subtitle: string
  status: 'running' | 'waiting' | 'warm_pool' | 'idle' | string
  status_label: string
}

export interface OverviewRecentAudit {
  id: string
  title: string
  at: string
  plane: string
  result: 'slack_pending' | 'denied' | 'allowed' | string
  result_label: string
}

interface OverviewRecentDeliverable {
  id: string
  name: string
  kind: 'html' | 'md' | 'canvas' | 'image' | string
  at: string
  summary: string
}

export type DaemonNetworkPhase = 'online' | 'offline_hibernating' | 'recovering'

export interface DaemonNetworkStatus {
  schema?: number
  phase: DaemonNetworkPhase
  since_ms: number
  updated_at_ms: number
  reason: string | null
  offline_count: number
  last_recovery_at_ms: number | null
}

export interface QuotaHibernationStatus {
  schema: number
  active: boolean
  since_ms: number
  updated_at_ms: number
  reason: string | null
  email_masked: string | null
  plan_tier: string | null
  gemini_reset_at_ms: number | null
  claude_reset_at_ms: number | null
  earliest_reset_at_ms: number | null
  paused_sessions: number
  last_woke_at_ms: number | null
}

export interface OverviewResponse {
  updated_at: string
  capabilities?: ConsoleCapabilities
  slack_enabled?: boolean
  slack_connected?: boolean
  network?: DaemonNetworkStatus
  quota_hibernation?: QuotaHibernationStatus
  verdict: {
    level: VerdictLevel
    headline: string
    detail: string
  }
  kpis: {
    active_clones: {
      value: number
      badge: string
      meta_left: string
      meta_right: string
      spark: number[]
    }
    todos_doing: {
      value: number
      badge: string
      meta_left: string
      meta_right: string
      spark: number[]
    }
    slack_pending: {
      value: number
      badge: string
      earliest_step_up_sec: number | null
      meta_left: string
      meta_right: string
      spark: number[]
    }
    memory_health: {
      cache_hit_pct: number
      badge: string
      memory_pct: number
      user_pct: number
      spark: number[]
    }
  }
  signals: OverviewSignal[]
  hubs: {
    tasks_total: number
    deliverables_today: number
    audit_total: number
    slack_pending_total: number
  }
  todo_counts?: TodosCounts
  trend_7d: OverviewTrendPoint[]
  rhythm_24h: number[]
  clones: OverviewClone[]
  recent_audit: OverviewRecentAudit[]
  recent_deliverables: OverviewRecentDeliverable[]
}

/* ── 02 Todos / Deliverables / Inbox ──────────────────────────────────── */

export type TodoColumn = 'backlog' | 'doing' | 'review' | 'done'
export type TodoPriority = 'P0' | 'P1' | 'P2'

export interface TodoStep {
  text: string
  done: boolean
}

export interface TodoItem {
  id: string
  column: TodoColumn
  priority: TodoPriority
  title: string
  description: string
  source: string
  tags: string[]
  steps: TodoStep[]
  agent: string | null
  session_slot: string | null
  artifact_paths: string[]
  created_at: string
  updated_at: string
  completed_at: string | null
  order: number
}

interface TodosCounts {
  backlog: number
  doing: number
  review: number
  done: number
  total: number
}

export interface TodosResponse {
  items: TodoItem[]
  counts: TodosCounts
}

export interface CreateTodoInput {
  title: string
  description?: string
  priority?: TodoPriority
  column?: TodoColumn
  source?: string
  tags?: string[]
  steps?: { text: string; done?: boolean }[]
}

export interface PatchTodoInput {
  title?: string
  description?: string
  priority?: TodoPriority
  column?: TodoColumn
  tags?: string[]
  steps?: TodoStep[]
  agent?: string | null
  session_slot?: string | null
  artifact_paths?: string[]
  order?: number
}

export interface DeliverableItem {
  id: string
  filename: string
  rel_path: string
  kind: string
  channel: string
  summary: string
  size_bytes: number
  created_at: string
  preview_url: string
  download_url: string
  width?: number | null
  height?: number | null
}

export interface DeliverablesResponse {
  items: DeliverableItem[]
  total?: number
  has_more?: boolean
  offset?: number
  limit?: number
}

export interface InboxMediaItem {
  id: string
  filename: string
  rel_path: string
  mime: string
  size_bytes: number
  received_at: string
  scope: string
  preview_url: string
  width?: number | null
  height?: number | null
}

export interface InboxResponse {
  used_bytes: number
  quota_bytes: number
  items: InboxMediaItem[]
  total?: number
  has_more?: boolean
  offset?: number
  limit?: number
}

export interface SpaceTextChunkResponse {
  content: string
  offset: number
  bytes_read: number
  next_offset: number
  total_bytes: number
  has_more: boolean
  is_binary: boolean
}

export interface AgentDispatchAck {
  ok?: boolean
  queued: boolean
  id: string
  bot_name?: string
  message?: string
}

/* ── 03 Knowledge ─────────────────────────────────────────────────────── */

export interface KnowledgeMemoryCard {
  id: string
  category: string
  title: string
  rel_path: string
  scope: 'owner' | 'shared' | 'channel' | string
  locked: boolean
  editable?: boolean
  body: string | null
  tags: string[]
  freshness_pct: number
  updated_at: string
}

export interface BrainPillarsSummary {
  persona: number
  roles: number
  decisions: number
  journal: number
  threads: number
  memory: number
  knowledge: number
  contacts: number
  channels: number
  db_size_bytes: number
}

export interface KnowledgeMemoryResponse {
  scope: string
  available_channels: { id: string; name: string }[]
  budgets: {
    memory_chars: number
    memory_max: number
    user_chars: number
    user_max: number
    cache_hit_pct: number
    indexed_docs: number
    half_life_days: number
  }
  brain_pillars?: BrainPillarsSummary
  categories: string[]
  cards: KnowledgeMemoryCard[]
}

export interface KnowledgePersonaCard {
  id: string
  kind: string
  rel_path?: string | null
  badge: string
  tone: 'primary' | 'moss' | 'amber' | 'neutral' | 'crimson'
  readonly: boolean
  editable?: boolean
  can_open_finder?: boolean
  home_display?: string
  title: string
  body: string
  meta?: string
  examples?: { bad: string; good: string }[]
  entries?: { dir?: string; name: string; count: number; note: string }[]
}

export interface IdentityDriftInfo {
  detected: boolean
  slack_name: string
  identity_file_name: string
  identity_name_mismatch: boolean
  has_legacy_moss_soul: boolean
  synced_from_slack: boolean
}

export interface PersonaDialsValues {
  honesty: number
  humor: number
  warmth: number
  brevity: number
}

export interface PersonaPresetOption extends PersonaDialsValues {
  id: string
  label: string
  archetype: string
  summary: string
}

export interface PersonaDialsInfo extends PersonaDialsValues {
  preset: string | null
  defaults: PersonaDialsValues
  presets: PersonaPresetOption[]
}

export interface UpdatePersonaDialsInput {
  preset?: string
  honesty?: number
  humor?: number
  warmth?: number
  brevity?: number
  reset?: boolean
}

export interface UpdatePersonaDialsResponse {
  ok: boolean
  dials: PersonaDialsInfo
}

export interface KnowledgePersonaResponse {
  cards: KnowledgePersonaCard[]
  identity_drift?: IdentityDriftInfo
  dials?: PersonaDialsInfo
}

export interface SyncPersonaIdentityResponse {
  synced: boolean
  name: string
  updated_files: string[]
}

/* ── 03b Moss Dream (Idle Sleep-Time Consolidation) ────────────────────── */

export type DreamTrigger = 'scheduled' | 'manual'
export type DreamMode = 'hybrid' | 'deterministic_only'
export type DreamStatus = 'completed' | 'skipped' | 'failed'
export type DreamModuleId = 'memory_space' | 'slack_voice' | 'colleagues' | 'fleet_ops'

export interface DreamModulesConfig {
  memory_space: boolean
  slack_voice: boolean
  colleagues: boolean
  fleet_ops: boolean
}

export interface DreamConfig {
  enabled: boolean
  window_start_hour: number
  window_end_hour: number
  min_idle_mins: number
  min_interval_hours: number
  deliver_digest: boolean
  modules: DreamModulesConfig
}

export interface DreamState {
  last_run_at_ms: number | null
  last_run_id: string | null
  last_status: DreamStatus | null
  last_trigger: DreamTrigger | null
  consecutive_failures: number
  total_runs: number
  pending_digest_run_id: string | null
}

export interface DreamEligibility {
  eligible: boolean
  reason: string
  next_eligible_at_ms: number | null
}

export interface DreamModuleSummary {
  module: DreamModuleId
  enabled: boolean
  findings_count: number
  actions_count: number
  summary: string
  highlights?: string[]
}

export interface DreamReport {
  run_id: string
  started_at_ms: number
  finished_at_ms: number
  trigger: DreamTrigger
  mode: DreamMode
  status: DreamStatus
  skip_reason?: string | null
  error?: string | null
  dry_run: boolean
  modules: DreamModuleSummary[]
  actions_applied: string[]
  proposals_created: string[]
  digest_markdown: string
  digest_delivered: boolean
}

export interface DreamPayload {
  host_mode_enabled: boolean
  config: DreamConfig
  state: DreamState
  eligibility: DreamEligibility
  latest_report: DreamReport | null
  recent_runs: DreamReport[]
}

export interface DreamConfigUpdatePayload {
  enabled?: boolean
  window_start_hour?: number
  window_end_hour?: number
  min_idle_mins?: number
  min_interval_hours?: number
  deliver_digest?: boolean
  modules?: Partial<DreamModulesConfig>
}

export interface DreamRunRequest {
  no_llm?: boolean
  dry_run?: boolean
  module?: DreamModuleId
}

export interface DreamRunResponse {
  report: DreamReport
  dream: DreamPayload
}

/* ── 04 Contacts ──────────────────────────────────────────────────────── */

export type ContactPresence = 'active' | 'away' | 'offline'
export type ContactLocalPeriod = 'working' | 'evening' | 'off_hours'
export type ContactMbtiConfidence = 'low' | 'medium' | 'high' | 'confirmed'
export type ContactRequiredTag = 'language' | 'timezone'

export interface ContactLocalTime {
  hhmm: string
  offset_label: string
  period: ContactLocalPeriod | string
  hour: number
}

export interface ContactColleague {
  uid: string
  name: string
  username?: string | null
  slack_team?: string | null
  member_kind?: 'human' | 'agent'
  is_owner?: boolean
  is_whitelisted?: boolean
  followed?: boolean
  dm_locked?: boolean
  has_avatar?: boolean
  avatar_url?: string | null
  initials: string
  role: string
  primary_channel: string
  last_seen: string
  activity_7d: number[]
  has_private_notes: boolean
  public_summary: string
  language?: string | null
  timezone?: string | null
  tz_offset_secs?: number | null
  local_time?: ContactLocalTime | null
  presence?: ContactPresence | string | null
  presence_updated_at?: string | null
  status_emoji?: string | null
  status_text?: string | null
  mbti?: string | null
  mbti_confidence?: ContactMbtiConfidence | string | null
  mbti_notes?: string | null
  tags?: string[]
  missing_required_tags?: ContactRequiredTag[]
}

export interface ContactProfileUpdateInput {
  language?: string
  timezone?: string
  mbti?: string | null
  mbti_confidence?: ContactMbtiConfidence
  mbti_notes?: string
  tags?: string[]
  role?: string
  notes?: string
}

export interface ContactProfileUpdateResponse {
  ok: boolean
  contact: ContactColleague
}

export interface ChannelMemberInfo {
  uid: string
  name: string
  username?: string | null
  initials: string
  member_kind: 'human' | 'agent'
  is_owner: boolean
  role: string
  has_avatar: boolean
  avatar_url?: string | null
}

export interface ContactChannel {
  id: string
  name: string
  topic: string
  purpose: string
  is_private?: boolean
  member_count: number
  is_member?: boolean | null
  owner_in_channel?: boolean
  channel_active?: boolean
  role_members?: string[]
  role_reviewers?: string[]
  channel_members?: ChannelMemberInfo[]
  warm_pool: { active: boolean; remaining_min: number }
  role_mask: string
}

export interface ContactsResponse {
  owner_uid?: string | null
  slack_enabled?: boolean
  slack_connected?: boolean
  slack_team?: string | null
  dm_policy?: string
  colleagues: ContactColleague[]
  channels: ContactChannel[]
}

export interface ChannelRolesInput {
  members: string[]
  reviewers: string[]
}

export interface ChannelRolesResponse {
  ok: boolean
  channel_id: string
  members: string[]
  reviewers: string[]
}

/* ── 04b Team Topology (moss-team) ────────────────────────────────────── */

export interface TeamTopologyResponse {
  host_mode: boolean
  auto_enroll: boolean
  dm_policy: 'owner_only_deflect'
  owner: {
    uid: string | null
    name: string
    initials: string
    avatar_url: string | null
    has_avatar: boolean
  }
  moss_kube: {
    name: string
    avatar_url: string | null
    has_avatar: boolean
    backend: 'claude' | 'agy'
    mode: 'steward' | 'host'
    running: boolean
    slack_team: string
    active_workers: number
  }
  nodes: TeamSessionNode[]
  links: TeamPeerLink[]
  slack_channels: TeamSlackChannel[]
  slack_colleagues: TeamSlackColleague[]
  stats: {
    total: number
    managed: number
    unmanaged: number
    active?: number
    running: number
    busy: number
    waiting: number
    interrupted: number
    slack_humans: number
    slack_agents: number
    channels: number
  }
}

export interface ContextUsageSnapshot {
  used_tokens: number
  window_tokens: number
  pct: number
  tier_notified: number
  updated_at_ms: number
}

export interface TeamSessionNode {
  slot_id: string
  session_id: string
  name: string
  agent: 'claude' | 'agy'
  cwd: string
  status: 'running' | 'interrupted' | 'closed'
  busy: boolean
  attention: string | null
  enrolled: boolean
  parent_slot_id: string | null
  org_role: string | null
  team_group: string | null
  org_rev: number
  injected_rev: number
  prompt_synced: boolean
  subordinate_count: number
  peer_count: number
  idle_for_secs: number | null
  last_active_at_ms: number
  active_tasks?: {
    background: number
    subagent: number
    cron: number
  }
  context_usage?: ContextUsageSnapshot | null
  stop_notify_muted?: boolean
}

export interface TeamPeerLink {
  from_slot_id: string
  to_slot_id: string
  kind: 'peer' | 'collaborates_with'
  note: string | null
  created_at_ms: number
}

export interface TeamSlackChannel {
  channel_id: string
  name: string
  worker_active: boolean
  confidentiality: 'strict'
  bound_colleague_ids: string[]
}

export interface TeamSlackColleague {
  uid: string
  name: string
  initials: string
  member_kind: 'human' | 'agent'
  is_owner: boolean
  is_whitelisted: boolean
  followed?: boolean
  dm_locked: boolean
  avatar_url: string | null
  has_avatar: boolean
  channels: string[]
}

export interface TeamEnrollInput {
  slot_id: string
  parent_slot_id?: string | null
  org_role?: string | null
  team_group?: string | null
}

export interface TeamUpdateMemberInput {
  slot_id: string
  parent_slot_id?: string | null
  org_role?: string | null
  team_group?: string | null
}

export interface TeamAddLinkInput {
  from_slot_id: string
  to_slot_id: string
  kind?: 'peer' | 'collaborates_with'
  note?: string | null
}

/* ── 05 Audit (Strictly Read-Only) ────────────────────────────────────── */

export type AuditViewFilter =
  | 'all'
  | 'security'
  | 'isolation'
  | 'patrol'
  | 'delivery'
  | 'slack_pending'

export interface AuditRow {
  id: string
  at: string
  actor: string
  actor_type: string
  plane: string
  severity: 'high' | 'warn' | 'info' | string
  category: string
  category_label: string
  action: string
  target: string
  result: 'slack_pending' | 'denied' | 'allowed' | string
  result_label: string
  step_up_remaining_sec?: number | null
  channel: string
  slot: string
  explanation: string
  kv: { k: string; v: string }[]
  raw: Record<string, unknown>
}

export interface AuditResponse {
  counts: {
    all: number
    security: number
    slack_pending: number
    isolation: number
    patrol: number
    delivery: number
  }
  total: number
  page: number
  page_size: number
  rows: AuditRow[]
}

export interface AuditBoardResponse {
  range: '24h' | '7d' | '30d'
  verdict: string
  kpis: {
    id: string
    label: string
    value: number | string
    tone: string
    drill_view: AuditViewFilter
  }[]
  outcomes?: {
    allowed: number
    denied: number
    slack_pending: number
    pass_rate_pct: number
  }
  planes?: {
    plane: string
    label: string
    count: number
    pct: number
  }[]
  trend: OverviewTrendPoint[]
  top_actors: { actor: string; plane?: string; count: number; pct: number }[]
  recent_alerts?: AuditRow[]
  health: {
    audit_bytes: number
    rotated_files: number
    daemon_uptime_sec: number
    step_up_pending: number
  }
}

/* ── 06 Skills ────────────────────────────────────────────────────────── */

export type SkillViewFilter =
  | 'all'
  | 'global'
  | 'user'
  | 'builtin'
  | 'pending'
  | 'quarantine'

export interface SkillItem {
  id: string
  name: string
  track: 'global' | 'user' | 'builtin' | 'quarantine' | string
  track_label: string
  target: string
  version: string
  status: 'active' | 'current' | 'pending' | 'outdated' | 'missing' | 'foreign' | 'quarantine' | 'builtin' | string
  status_label: string
  linter: string
  guard: 'safe' | 'caution' | 'dangerous' | string
  guard_label: string
  description: string
  path: string
  updated_label: string
  snapshot_count: number
  agent?: string
  installed_version?: string | null
  expected_version?: string | null
  source_repo?: string
  source_url?: string
  installed_commit?: string
  latest_commit?: string
  update_available?: boolean
  consistency_status?: 'consistent' | 'version_drift' | 'update_available' | 'unpinned' | string
  consistency_detail?: string
  override_active?: boolean
  override_content?: string | null
  override_updated_at?: string | null
}

export interface SkillsResponse {
  counts: {
    all: number
    global: number
    user: number
    builtin: number
    pending: number
    quarantine: number
    updates_available?: number
    drift?: number
  }
  updates_checked_at?: string | null
  items: SkillItem[]
}

export interface SkillCheckUpdatesResponse {
  checked_at: string
  checked_repos: number
  failed_repos: number
  updates_available: number
  drift: number
  message: string
}

export interface SkillDispatchUpgradeResponse {
  ok: boolean
  queued: boolean
  id: string
  command: string
  target_count: number
  message: string
}

export interface SkillDetailResponse {
  item: SkillItem
  body_markdown: string
  linter_findings: string[]
  guard_findings: string[]
  snapshots: { id: string; created_at: string }[]
  override_active?: boolean
  override_content?: string | null
  override_updated_at?: string | null
  pending_proposal?: {
    id: string
    summary: string
    diff_preview: string
    status: 'pending_in_slack' | string
  }
}

/* ── 07 Runtime & 5-Watch Patrol ──────────────────────────────────────── */

export interface RuntimeItem {
  id: 'cc-moss' | 'claude' | 'agy' | 'tmux' | string
  label: string
  installed: boolean
  path?: string | null
  version?: string | null
  latest_version?: string | null
  status: 'ok' | 'update_available' | 'outdated_sessions' | 'unlinked_sessions' | 'missing' | string
  status_label: string
  update_available: boolean
  stale_sessions: number
  unlinked_sessions: number
  cron_protected_sessions: number
  codesign_ok?: boolean | null
  repair_hint?: string | null
}

interface DiskHealth {
  avail_gib: number
  total_gib: number
  used_pct: number
  level: 'ok' | 'warn' | 'urgent' | string
  summary: string
  hint?: string | null
}

interface EnvHygiene {
  claude_hooks: string
  agy_hooks: string
  toolkit_healthy: boolean
  toolkit_detail: string
  t_alias_ok: boolean
  t_alias_detail: string
  tcc_documents_ok: boolean
  tcc_detail: string
  status: 'ok' | 'warn' | 'alert' | string
  issues: string[]
}

export interface WatchModuleStatus {
  id: string
  label: string
  cadence: string
  status: 'ok' | 'warn' | 'alert' | 'idle' | string
  last_run_at?: string | null
  summary: string
  detail?: string | null
}

export interface RuntimeWatchResponse {
  updated_at: string
  checked_at?: string | null
  auto_upgrade: 'autonomous' | 'window' | 'notify' | 'off' | string
  maintenance_window?: string | null
  disable_claude_autoupdater: boolean
  disable_agy_autoupdater?: boolean
  alert_count: number
  runtimes: RuntimeItem[]
  disk: DiskHealth
  hygiene: EnvHygiene
  watches: WatchModuleStatus[]
  message?: string
}

/* ── agy accounts & quota (GET /api/v1/agy/accounts) ─────────────────── */

export interface AgyQuotaBucket {
  remaining_fraction: number
  reset_at_ms?: number | null
  exhausted: boolean
}

export interface AgyAccountSession {
  name: string
  model?: string | null
  model_family?: 'gemini' | 'claude' | 'other' | string | null
  source: 'tmux' | 'terminal' | string
  stale_account: boolean
}

export interface AgyAccount {
  account_key: string
  email_masked: string
  plan_tier?: string | null
  is_active_login: boolean
  observed_at_ms: number
  buckets: Partial<
    Record<'gemini_5h' | 'gemini_weekly' | 'claude_5h' | 'claude_weekly' | string, AgyQuotaBucket>
  >
  sessions: AgyAccountSession[]
}

export interface AgyActiveLogin {
  email_masked: string
  plan_tier?: string | null
  detected_at_ms: number
  auth_method?: string | null
}

export interface AgyFailoverEvent {
  session: string
  from: string
  to: string
  at_ms: number
}

export interface AgyAccountsResponse {
  active_login: AgyActiveLogin | null
  accounts: AgyAccount[]
  migration: { pending: number; queued: number; asked_at_ms: number | null }
  recent_failovers: AgyFailoverEvent[]
  tap_installed: boolean
  hibernation?: QuotaHibernationStatus
  logged_out?: boolean
  logged_out_at_ms?: number | null
  last_known_email_masked?: string | null
}

export interface AgyQuotaRefreshResponse {
  schema: number
  probed: boolean
  hibernation: QuotaHibernationStatus
  accounts: AgyAccountsResponse
}

export interface RuntimeReconcileResponse {
  ok: boolean
  updated_count: number
  updated: string[]
  message: string
}

export interface RuntimeDispatchUpgradeResponse {
  ok: boolean
  queued: boolean
  id: string
  target: string
  command: string
  message: string
}

/* ── Footer Exclusive Switches & SSE ──────────────────────────────────── */

export type CronTriggerKind = 'recurring' | 'once'
export type CronTargetKind = 'slack' | 'session'
export type CronExecutionMode = 'agent' | 'no_agent'

export interface CronJobItem {
  id: string
  name: string
  trigger_kind?: CronTriggerKind
  schedule?: string
  run_at_ms?: number | null
  completed_at_ms?: number | null
  target_kind?: CronTargetKind
  target_id?: string | null
  mode?: CronExecutionMode
  prompt?: string | null
  command?: string[] | null
  enabled: boolean
  last_run_at?: string | null
}

export interface CronJobMutationInput {
  name: string
  trigger_kind: CronTriggerKind
  schedule?: string
  after?: string
  run_at_ms?: number | null
  target_kind: CronTargetKind
  target_id?: string | null
  mode: CronExecutionMode
  prompt?: string | null
  command?: string[] | null
  enabled?: boolean
}

export interface SwitchesResponse {
  cron_jobs: CronJobItem[]
  slack_enabled?: boolean
  slack_connected?: boolean
  slack_join_intro: boolean
  token_meta: {
    path_display: string
    mode: string
    agent_blocked: boolean
  }
  macos_owned_note: string
}

export interface PatchSwitchesInput {
  slack_join_intro?: boolean
  cron_toggles?: { id: string; enabled: boolean }[]
}

/* ── 08 Multi-Zone P2P Mesh Topology ──────────────────────────────────── */

export type MeshRole = 'sed' | 'router'
export type MeshNodeReadiness = 'restoring' | 'ready' | 'sleeping'
export type MeshPeerLinkState =
  | 'ws_connected'
  | 'standby'
  | 'ws_sleeping'
  | 'ws_reconnecting'
  | 'ssh_only'

export type MeshRouteEdgeKind =
  | 'direct_ws'
  | 'backbone_ws'
  | 'standby_failover'
  | 'multi_hop'
  | 'ssh_fallback'

export type MeshRouteEdgeState = 'active' | 'standby' | 'sleeping' | 'degraded'

export interface MeshZoneSummary {
  name: string
  hubs: string[]
  allow_intra_zone_failover: boolean
}

export interface MeshPeerTelemetry {
  app_version?: string | null
  moss_name?: string | null
  host_mode?: boolean
  running_sessions?: number
  slack_connected?: boolean
}

export interface MeshRouteEntry {
  device_id: string
  zone: string
  via_hub?: string | null
  hop_count: number
  node_state: MeshNodeReadiness
  rtt_ms: number | null
}

export interface MeshPeerNode {
  peer: string
  zone: string | null
  role_hint: MeshRole
  is_primary_hub: boolean
  state: MeshPeerLinkState
  peer_node_state: MeshNodeReadiness
  ws_configured: boolean
  psk_configured: boolean
  rtt_ms: number | null
  rtt_history_ms: number[]
  last_seen_ms: number | null
  last_error: string | null
  outbox_depth: number
  via_hub: string | null
  hop_count: number
  allow_inbound: boolean
  allow_outbound: boolean
  telemetry?: MeshPeerTelemetry | null
}

export interface MeshRouteEdge {
  source: string
  target: string
  zone: string | null
  kind: MeshRouteEdgeKind
  state: MeshRouteEdgeState
  rtt_ms: number | null
  hop_count: number
}

export interface MeshRecentEvent {
  id: string
  at: string
  direction: 'in' | 'out'
  peer: string
  slot: string
  transport: 'ws' | 'ssh' | 'queued' | string
  outcome: 'accepted' | 'queued' | 'rejected' | 'error' | string
  message: string
}

export interface MeshTopologyResponse {
  schema: number
  device_id: string
  role: MeshRole
  listen_addr: string | null
  allow_cross_zone_relay: boolean
  local_node_state: MeshNodeReadiness
  uds_active: boolean
  updated_at_ms: number
  zones: MeshZoneSummary[]
  peers: MeshPeerNode[]
  edges: MeshRouteEdge[]
  routes?: MeshRouteEntry[] | null
  recent_events: MeshRecentEvent[]
  stats: {
    zone_count: number
    peer_count: number
    connected_count: number
    standby_count: number
    sleeping_count: number
    outbox_total: number
    avg_rtt_ms: number | null
  }
}

export interface MeshPingResponse {
  ok: boolean
  peer: string
  rtt_ms?: number | null
  zone?: string | null
  peer_state?: MeshNodeReadiness | string | null
  transport: 'ws' | 'ssh' | 'offline' | string
  reason?: string | null
}

export interface MeshFlushResponse {
  ok: boolean
  delivered: number
  buffered: number
  reason?: string | null
}

export interface MeshRemoteSession {
  slot_id: string
  name: string
  agent: string
  status: string
  activity: string
  busy: boolean
  attention?: string | null
  cwd_label?: string | null
  last_active_ms?: number | null
}

export interface MeshPeerSessionsResponse {
  ok: boolean
  peer: string
  zone?: string | null
  transport: 'ws' | 'ssh' | 'none'
  rtt_ms: number | null
  hop_count: number
  via_hub?: string | null
  sessions: MeshRemoteSession[]
  error?: string | null
}

export interface MeshPeerSendRequest {
  slot: string
  body: string
  urgent?: boolean
}

export interface MeshPeerSendResponse {
  ok: boolean
  peer: string
  slot: string
  message_id?: string | null
  delivered: boolean
  queued: boolean
  transport: 'ws' | 'outbox' | string
  rtt_ms?: number | null
  delivery_status?: string | null
  error?: string | null
}

export type MossEventKind =
  | 'overview'
  | 'todos'
  | 'audit'
  | 'team'
  | 'mesh'
  | 'step_up'
  | 'switches'
  | 'pulse'
  | string

export type MossSseEventType = 'pulse' | 'state' | 'message'

export interface MossPulseEvent {
  eventType: MossSseEventType
  kind?: MossEventKind
  slack_pending_total?: number
  step_up_pending?: number
  earliest_step_up_sec?: number | null
  ts?: string | number
}

export type MossSseStatus = 'connected' | 'reconnecting' | 'offline' | 'demo'
