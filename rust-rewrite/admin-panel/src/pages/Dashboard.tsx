import { Link } from 'react-router-dom'
import { useJobs } from '../api/jobs'
import { useRpcInfo, useRecentErrors } from '../api/diagnostics'
import { getOverallStatus } from '../lib/indexerStatus'
import StatusBanner from '../components/dashboard/StatusBanner'
import SystemOverview from '../components/dashboard/SystemOverview'
import ErrorState from '../components/shared/ErrorState'
import { AlertTriangle } from 'lucide-react'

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

function timeSince(isoStr: string): string {
  const diff = Date.now() - new Date(isoStr).getTime()
  if (diff < 1000) return 'just now'
  if (diff < 60_000) return `${Math.floor(diff / 1000)}s ago`
  if (diff < 3600_000) return `${Math.floor(diff / 60_000)}m ago`
  return `${Math.floor(diff / 3600_000)}h ago`
}

function RecentErrorsFeed() {
  const { data } = useRecentErrors(15_000)

  if (!data || data.count === 0) return null

  return (
    <div className="mt-6">
      <h2 className="text-sm font-bold text-text mb-3 flex items-center gap-2">
        <AlertTriangle className="w-4 h-4 text-danger" />
        Recent Errors ({data.count})
      </h2>
      <div className="bg-surface rounded-lg border border-danger/20 overflow-hidden">
        <div className="max-h-64 overflow-y-auto">
          {data.errors.slice(0, 20).map((err, i) => (
            <div
              key={`${err.timestamp}-${i}`}
              className="px-4 py-2.5 border-b border-primary/10 last:border-b-0 hover:bg-danger/5 transition-colors"
            >
              <div className="flex items-center justify-between mb-1">
                <Link
                  to="/system?tab=worker"
                  className="text-xs text-danger hover:text-primary hover:underline"
                >
                  {err.jobName}
                </Link>
                <span className="text-xs text-text-secondary">{timeSince(err.timestamp)}</span>
              </div>
              <p className="text-xs text-text-secondary leading-relaxed truncate" title={err.error}>
                {err.error}
              </p>
            </div>
          ))}
        </div>
      </div>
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

  const overallStatus = getOverallStatus(jobs.data.indexers)

  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">Dashboard</h1>

      <StatusBanner
        indexers={jobs.data.indexers}
        safes={jobs.data.counts.safes}
        chainHead={chainHead}
        transactionCount={jobs.data.counts.transactions}
      />

      {overallStatus === 'green' ? (
        <>
          <RecentErrorsFeed />
        </>
      ) : (
        <>
          <RecentErrorsFeed />

          <div className="mt-6">
            <SystemOverview
              jobs={jobs.data}
              rpc={rpc.data}
              showOnlyUnhealthy
            />
          </div>
        </>
      )}
    </div>
  )
}
