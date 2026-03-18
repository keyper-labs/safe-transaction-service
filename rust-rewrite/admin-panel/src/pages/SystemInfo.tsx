import { useSearchParams } from 'react-router-dom'
import Tabs from '../components/shared/Tabs'
import WorkerTab from '../components/system/WorkerTab'
import IndexingTab from '../components/system/IndexingTab'
import InfrastructureTab from '../components/system/InfrastructureTab'
import ConfigTab from '../components/system/ConfigTab'

const TAB_DEFS = [
  { id: 'worker', label: 'Workers' },
  { id: 'indexing', label: 'Indexing' },
  { id: 'infra', label: 'Infrastructure' },
  { id: 'config', label: 'Config' },
]

const VALID_TABS = new Set(TAB_DEFS.map((t) => t.id))
const DEFAULT_TAB = 'worker'

export default function SystemInfo() {
  const [searchParams, setSearchParams] = useSearchParams()
  const rawTab = searchParams.get('tab') ?? DEFAULT_TAB
  const activeTab = VALID_TABS.has(rawTab) ? rawTab : DEFAULT_TAB

  function handleTabChange(id: string) {
    setSearchParams({ tab: id }, { replace: true })
  }

  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">System Info</h1>
      <Tabs tabs={TAB_DEFS} activeTab={activeTab} onChange={handleTabChange} />
      {activeTab === 'worker' && <WorkerTab />}
      {activeTab === 'indexing' && <IndexingTab />}
      {activeTab === 'infra' && <InfrastructureTab />}
      {activeTab === 'config' && <ConfigTab />}
    </div>
  )
}
