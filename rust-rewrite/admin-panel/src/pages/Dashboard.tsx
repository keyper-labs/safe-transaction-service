import { useJobs } from '../api/jobs'
import { useRpcInfo } from '../api/diagnostics'
import StatusBanner from '../components/dashboard/StatusBanner'
import SystemOverview from '../components/dashboard/SystemOverview'
import ErrorState from '../components/shared/ErrorState'

function Skeleton() {
  return (
    <div className="space-y-6 animate-pulse">
      <div className="h-20 bg-surface rounded-lg" />
      <div className="h-40 bg-surface rounded-lg" />
      <div className="h-16 bg-surface rounded-lg" />
      <div className="h-16 bg-surface rounded-lg" />
    </div>
  )
}

export default function Dashboard() {
  const jobs = useJobs(15_000)
  const rpc = useRpcInfo()

  if (jobs.isLoading) {
    return (
      <div>
        <h1 className="text-lg font-bold text-text mb-6">Dashboard</h1>
        <Skeleton />
      </div>
    )
  }

  if (jobs.error) {
    return (
      <div>
        <h1 className="text-lg font-bold text-text mb-6">Dashboard</h1>
        <ErrorState error={jobs.error} onRetry={() => jobs.refetch()} />
      </div>
    )
  }

  if (!jobs.data) return null

  const chainHead = jobs.data.indexers.length > 0
    ? Math.max(...jobs.data.indexers.map((i) => i.chainHead))
    : 0

  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">Dashboard</h1>

      <StatusBanner
        indexers={jobs.data.indexers}
        safes={jobs.data.counts.safes}
        chainHead={chainHead}
      />

      <SystemOverview
        jobs={jobs.data}
        rpc={rpc.data}
      />
    </div>
  )
}
