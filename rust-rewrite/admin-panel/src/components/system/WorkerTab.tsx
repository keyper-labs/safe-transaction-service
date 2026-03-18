import { useWorkerStatus } from '../../api/diagnostics'
import ErrorState from '../shared/ErrorState'
import { formatNumber } from '../../lib/utils'

function SectionSkeleton({ title, rows }: { title: string; rows: number }) {
  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">{title}</h2>
      <div className="space-y-2 animate-pulse">
        {Array.from({ length: rows }).map((_, i) => (
          <div key={i} className="h-10 bg-surface rounded-lg" />
        ))}
      </div>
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

function statusBadge(status: string) {
  if (status === 'ok') return <span className="text-xs bg-success/10 text-success px-1.5 py-0.5 rounded">OK</span>
  if (status === 'error') return <span className="text-xs bg-danger/10 text-danger px-1.5 py-0.5 rounded">Error</span>
  return <span className="text-xs bg-warning/10 text-warning px-1.5 py-0.5 rounded">{status}</span>
}

export default function WorkerTab() {
  const { data, isLoading, error, refetch } = useWorkerStatus(10_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Worker Status" rows={4} />

  const hasHeartbeats = data.heartbeats.length > 0

  // Anomaly-first: dead heartbeats before alive ones
  const sortedHeartbeats = [...data.heartbeats].sort((a, b) => {
    if (a.alive === b.alive) return 0
    return a.alive ? 1 : -1
  })

  // Anomaly-first: sort jobs with status === 'error' first in the schedule table
  const sortedSchedule = [...(data.schedule ?? [])].sort((a, b) => {
    const runA = data.jobs.find((j) => j.jobName === a.jobName)
    const runB = data.jobs.find((j) => j.jobName === b.jobName)
    const aError = runA?.status === 'error' ? 0 : 1
    const bError = runB?.status === 'error' ? 0 : 1
    return aError - bError
  })

  return (
    <div className="space-y-6">
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Worker Status</h2>

        {hasHeartbeats ? (
          <div className="flex items-center gap-4 mb-4">
            {sortedHeartbeats.map((hb) => (
              <div key={hb.shardId} className="flex items-center gap-2">
                <span className={`inline-block w-2 h-2 rounded-full ${hb.alive ? 'bg-success animate-pulse' : 'bg-danger'}`} />
                <span className="text-xs text-text-secondary">
                  Shard <span className="font-mono">{hb.shardId}</span>: {hb.alive && hb.lastSeen ? timeSince(hb.lastSeen) : 'offline'}
                </span>
              </div>
            ))}
          </div>
        ) : (
          <p className="text-xs text-text-secondary mb-4">No worker heartbeats detected. Is the worker running?</p>
        )}

        {data.adaptiveLimits.length > 0 && (
          <div className="mb-4">
            <p className="text-xs text-text-secondary mb-2">Adaptive Batch Limits</p>
            <div className="flex items-center gap-3 flex-wrap">
              {data.adaptiveLimits.map((al) => (
                <span key={al.indexer} className="text-xs bg-surface border border-primary/10 rounded px-2 py-1">
                  {al.indexer}: <span className="font-mono">{al.currentLimit ? formatNumber(al.currentLimit) : '\u2014'}</span>
                </span>
              ))}
            </div>
          </div>
        )}

        {/* Full schedule merged with run data */}
        <div className="bg-surface rounded-lg border border-primary/10 overflow-auto max-h-[70vh]">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt sticky top-0 z-10">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Job</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Schedule</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Queue</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Last Run</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Duration</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Status</th>
              </tr>
            </thead>
            <tbody>
              {sortedSchedule.map((entry) => {
                const run = data.jobs.find((j) => j.jobName === entry.jobName)
                return (
                  <tr key={entry.jobName} className="hover:bg-primary/5 transition-colors" title={run?.error || undefined}>
                    <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text">{entry.jobName}</td>
                    <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary">{entry.schedule}</td>
                    <td className="px-4 py-2.5 border-t border-primary/10">
                      <span className="text-xs bg-primary/10 text-primary px-1.5 py-0.5 rounded">{entry.queue}</span>
                    </td>
                    <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary text-right">
                      {run ? timeSince(run.lastRun) : <span className="text-text-secondary/50">{'\u2014'}</span>}
                    </td>
                    <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary font-mono text-right">
                      {run ? `${run.durationMs}ms` : <span className="text-text-secondary/50">{'\u2014'}</span>}
                    </td>
                    <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-center">
                      {run ? statusBadge(run.status) : <span className="text-xs text-text-secondary/50">Pending</span>}
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>

        <p className="text-xs text-text-secondary mt-2">Auto-refresh: 10s</p>
      </div>
    </div>
  )
}
