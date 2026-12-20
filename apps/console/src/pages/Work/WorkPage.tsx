import { RiFolder3Line, RiKanbanView2 } from '@remixicon/react'
import { useCallback, useEffect, useMemo, useState } from 'react'
import { useCapabilities } from '../../components/CapabilitiesContext'
import { CapabilityGate } from '../../components/CapabilityGate'
import { AdaptiveTabSwitch, SwapStage, type AdaptiveTabItem } from '../../components/larry-ui'
import { isOneOf, usePersistedState } from '../../lib/usePersistedState'
import { SpacePage } from '../Space/SpacePage'
import { TodosPage } from '../Todos/TodosPage'

export type WorkTab = 'todos' | 'space'

const isWorkTab = isOneOf<WorkTab>(['todos', 'space'])

export interface WorkPageProps {
  botName?: string
  initialTab?: WorkTab
  initialFolder?: string | null
  activeTodosCount?: number | null
  refreshSeq?: number
  onTabChange?: (tab: WorkTab) => void
  onFolderParamChange?: (folderParam: string | null) => void
  onTodosCountChange?: (activeCount: number) => void
  onNavigate?: (href: string) => void
}

export function WorkPage({
  botName = 'Moss',
  initialTab,
  initialFolder = null,
  activeTodosCount = null,
  refreshSeq = 0,
  onTabChange,
  onFolderParamChange,
  onTodosCountChange,
  onNavigate,
}: Readonly<WorkPageProps>) {
  const caps = useCapabilities()
  const [persistedTab, setPersistedTab] = usePersistedState<WorkTab>('work.tab', 'todos', {
    validate: isWorkTab,
  })
  const [tab, setTab] = useState<WorkTab>(initialTab ?? persistedTab)

  useEffect(() => {
    if (initialTab !== undefined) {
      setTab(initialTab)
      setPersistedTab(initialTab)
    }
  }, [initialTab, setPersistedTab])

  const handleTabChange = useCallback(
    (next: WorkTab) => {
      setTab(next)
      setPersistedTab(next)
      onTabChange?.(next)
    },
    [onTabChange, setPersistedTab],
  )

  const tabs: readonly AdaptiveTabItem<WorkTab>[] = useMemo(
    () => [
      {
        value: 'todos',
        label: '任务',
        count: activeTodosCount !== null && activeTodosCount > 0 ? activeTodosCount : undefined,
        icon: RiKanbanView2,
      },
      {
        value: 'space',
        label: '空间',
        icon: RiFolder3Line,
      },
    ],
    [activeTodosCount],
  )

  const workHeaderCenter = useMemo(
    () => (
      <AdaptiveTabSwitch
        size="sm"
        variant="pill-tabs"
        label="工作视图切换"
        items={tabs}
        value={tab}
        onChange={handleTabChange}
      />
    ),
    [tabs, tab, handleTabChange],
  )

  if (!caps.host_mode) {
    return <CapabilityGate capability="host_mode" feature="work" manageChrome />
  }

  return (
    <SwapStage
      activeKey={tab}
      slot="work-tab-stage"
      className="flex min-h-0 min-w-0 flex-1 flex-col"
    >
      {tab === 'todos' ? (
        <TodosPage
          botName={botName}
          headerCenter={workHeaderCenter}
          refreshSeq={refreshSeq}
          onTodosCountChange={onTodosCountChange}
          onNavigate={onNavigate}
        />
      ) : (
        <SpacePage
          botName={botName}
          headerCenter={workHeaderCenter}
          initialFolder={initialFolder}
          refreshSeq={refreshSeq}
          onFolderParamChange={onFolderParamChange}
        />
      )}
    </SwapStage>
  )
}
