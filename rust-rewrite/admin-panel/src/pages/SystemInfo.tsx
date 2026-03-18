import { useState } from 'react'
import { Check, X, Loader2, Eye, EyeOff } from 'lucide-react'
import { useServiceInfo, useSingletons, useDeployments, useIndexersDetail, useWorkerStatus, useRpcHealth, useDbStats, testConnection } from '../api/diagnostics'
import { getApiBaseUrl, getChainId } from '../api/client'
import Address from '../components/shared/Address'
import ErrorState from '../components/shared/ErrorState'
import { formatNumber, formatBytes } from '../lib/utils'

export default function SystemInfo() {
  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">System Info</h1>
      <div className="space-y-8">
        <ApiConnectionSection />
        <div className="border-t border-primary/10" />
        <WorkerStatusSection />
        <div className="border-t border-primary/10" />
        <IndexerCursorsSection />
        <div className="border-t border-primary/10" />
        <BlocksReorgSection />
        <div className="border-t border-primary/10" />
        <DatabaseSection />
        <div className="border-t border-primary/10" />
        <RpcHealthSection />
        <div className="border-t border-primary/10" />
        <ServiceSection />
        <div className="border-t border-primary/10" />
        <MasterCopiesSection />
        <div className="border-t border-primary/10" />
        <DeploymentsSection />
      </div>
    </div>
  )
}

function WorkerStatusSection() {
  const { data, isLoading, error, refetch } = useWorkerStatus(10_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Worker Status" rows={4} />

  const hasHeartbeats = data.heartbeats.length > 0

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

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Worker Status</h2>

      {hasHeartbeats ? (
        <div className="flex items-center gap-4 mb-4">
          {data.heartbeats.map((hb) => (
            <div key={hb.shardId} className="flex items-center gap-2">
              <span className={`inline-block w-2 h-2 rounded-full ${hb.alive ? 'bg-success animate-pulse' : 'bg-danger'}`} />
              <span className="text-xs text-text-secondary">
                Shard {hb.shardId}: {hb.alive && hb.lastSeen ? timeSince(hb.lastSeen) : 'offline'}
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
              <span key={al.indexer} className="text-xs bg-surface border border-primary/10 rounded px-2 py-1 font-mono">
                {al.indexer}: {al.currentLimit ? formatNumber(al.currentLimit) : '—'}
              </span>
            ))}
          </div>
        </div>
      )}

      {/* Full schedule merged with run data */}
      <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt">
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Job</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Schedule</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Queue</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Last Run</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Duration</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Status</th>
            </tr>
          </thead>
          <tbody>
            {(data.schedule ?? []).map((entry) => {
              const run = data.jobs.find((j) => j.jobName === entry.jobName)
              return (
                <tr key={entry.jobName} className="hover:bg-primary/5 transition-colors" title={run?.error || undefined}>
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono">{entry.jobName}</td>
                  <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary">{entry.schedule}</td>
                  <td className="px-4 py-2.5 border-t border-primary/10">
                    <span className="text-xs bg-primary/10 text-primary px-1.5 py-0.5 rounded">{entry.queue}</span>
                  </td>
                  <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary text-right">
                    {run ? timeSince(run.lastRun) : <span className="text-text-secondary/50">—</span>}
                  </td>
                  <td className="px-4 py-2.5 text-xs border-t border-primary/10 text-text-secondary font-mono text-right">
                    {run ? `${run.durationMs}ms` : <span className="text-text-secondary/50">—</span>}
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
  )
}

function IndexerCursorsSection() {
  const { data, isLoading, error, refetch } = useIndexersDetail(15_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Indexer Cursors" rows={3} />

  function statusColor(behind: number) {
    if (behind <= 0) return 'text-success'
    if (behind <= 100) return 'text-warning'
    return 'text-danger'
  }

  function statusLabel(behind: number) {
    if (behind <= 0) return 'Synced'
    if (behind > 10_000) return 'Stalled'
    return 'Behind'
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Indexer Cursors</h2>
      <p className="text-xs text-text-secondary mb-3">
        Chain head: <span className="font-mono text-text">{data.chainHead ? formatNumber(data.chainHead) : '—'}</span>
        <span className="ml-3">Auto-refresh: 15s</span>
      </p>
      <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt">
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Indexer</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Block</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Behind</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Status</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Shard</th>
            </tr>
          </thead>
          <tbody>
            {data.indexingCursors.map((c) => (
              <tr key={`${c.indexingType}-${c.shardId}`} className="hover:bg-primary/5 transition-colors">
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-medium">{c.name}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right">{formatNumber(c.blockNumber)}</td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${statusColor(c.behind)}`}>{formatNumber(c.behind)}</td>
                <td className={`px-4 py-2.5 text-xs border-t border-primary/10 ${statusColor(c.behind)}`}>{statusLabel(c.behind)}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">{c.shardId}</td>
              </tr>
            ))}
            {data.proxyFactories.map((pf) => (
              <tr key={pf.address} className="hover:bg-primary/5 transition-colors">
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-medium">
                  ProxyFactory
                  <span className="text-text-secondary text-xs ml-1 font-mono">{pf.address.slice(0, 8)}...</span>
                </td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right">{pf.currentBlock ? formatNumber(pf.currentBlock) : '—'}</td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${statusColor(pf.behind)}`}>{formatNumber(pf.behind)}</td>
                <td className={`px-4 py-2.5 text-xs border-t border-primary/10 ${statusColor(pf.behind)}`}>{statusLabel(pf.behind)}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary text-right">—</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  )
}

function BlocksReorgSection() {
  const { data, isLoading, error, refetch } = useIndexersDetail(15_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Blocks & Reorgs" rows={2} />

  const b = data.blocks
  const reorgRisk = b.unconfirmed > 0

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Blocks & Reorgs</h2>
      <div className="grid grid-cols-2 md:grid-cols-4 gap-3">
        <StatCard label="Total Blocks" value={formatNumber(b.total)} />
        <StatCard label="Confirmed" value={formatNumber(b.confirmed)} color="text-success" />
        <StatCard
          label="Unconfirmed"
          value={formatNumber(b.unconfirmed)}
          color={reorgRisk ? 'text-warning' : 'text-success'}
        />
        <StatCard label="Reorg Window" value={`${b.reorgWindow} blocks`} />
      </div>
      {reorgRisk && b.earliestUnconfirmed && (
        <div className="mt-3 bg-warning/10 border border-warning/20 rounded-lg px-4 py-2 text-sm text-warning">
          {b.unconfirmed} unconfirmed block{b.unconfirmed !== 1 ? 's' : ''} starting at block {formatNumber(b.earliestUnconfirmed)}.
          These may be affected by a chain reorganization.
        </div>
      )}
      {!reorgRisk && (
        <p className="mt-3 text-xs text-text-secondary">
          No unconfirmed blocks — no pending reorg risk.
        </p>
      )}
    </div>
  )
}

function DatabaseSection() {
  const { data, isLoading, error, refetch } = useDbStats(30_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Database" rows={4} />

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Database</h2>
      <div className="grid grid-cols-2 md:grid-cols-2 gap-3 mb-4">
        <StatCard label="Database Size" value={formatBytes(data.dbSize)} />
        <StatCard label="Active Connections" value={String(data.activeConnections)} />
      </div>
      {data.tables.length > 0 && (
        <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Table</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Rows</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Data</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Indexes</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Total</th>
              </tr>
            </thead>
            <tbody>
              {data.tables.map((t) => (
                <tr key={t.name} className="hover:bg-primary/5 transition-colors">
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono">{t.name}</td>
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">{formatNumber(t.rowCount)}</td>
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">{formatBytes(t.dataBytes)}</td>
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">{formatBytes(t.indexBytes)}</td>
                  <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right font-medium">{formatBytes(t.totalBytes)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="text-xs text-text-secondary mt-2">Auto-refresh: 30s</p>
    </div>
  )
}

function RpcHealthSection() {
  const { data, isLoading, error, refetch } = useRpcHealth(30_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="RPC Endpoints" rows={3} />

  if (data.error) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">RPC Endpoints</h2>
        <p className="text-sm text-text-secondary">{data.error}</p>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">RPC Endpoints</h2>
      <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt">
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Endpoint</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Block</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Latency</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Chain ID</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Status</th>
            </tr>
          </thead>
          <tbody>
            {data.endpoints.map((ep, i) => (
              <tr key={i} className="hover:bg-primary/5 transition-colors" title={ep.error || ep.clientVersion || undefined}>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono">{ep.url}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right">
                  {ep.blockNumber != null ? formatNumber(ep.blockNumber) : '—'}
                </td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${ep.latencyMs > 2000 ? 'text-danger' : ep.latencyMs > 500 ? 'text-warning' : 'text-text-secondary'}`}>
                  {ep.latencyMs}ms
                </td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">
                  {ep.chainId ?? '—'}
                </td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-center">
                  {ep.healthy ? (
                    <span className="inline-flex items-center gap-1.5">
                      <span className="inline-block w-2 h-2 rounded-full bg-success" />
                      <span className="text-xs text-success">OK</span>
                    </span>
                  ) : (
                    <span className="inline-flex items-center gap-1.5">
                      <span className="inline-block w-2 h-2 rounded-full bg-danger" />
                      <span className="text-xs text-danger">Error</span>
                    </span>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="text-xs text-text-secondary mt-2">Auto-refresh: 30s</p>
    </div>
  )
}

function StatCard({ label, value, color }: { label: string; value: string; color?: string }) {
  return (
    <div className="bg-surface border border-primary/10 rounded-lg p-3">
      <p className="text-xs text-text-secondary uppercase">{label}</p>
      <p className={`text-lg font-bold font-mono mt-1 ${color ?? 'text-text'}`}>{value}</p>
    </div>
  )
}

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

function ApiConnectionSection() {
  const [showKey, setShowKey] = useState(false)
  const [testResult, setTestResult] = useState<'idle' | 'loading' | 'success' | 'error'>('idle')
  const [testError, setTestError] = useState<string | null>(null)

  const apiUrl = getApiBaseUrl() || '(not configured)'
  const chainId = getChainId()
  const key = localStorage.getItem(`admin_api_key_${chainId}`) ?? ''
  const maskedKey = key ? key.slice(0, 4) + '...' + key.slice(-4) : '(not set)'

  async function handleTest() {
    setTestResult('loading')
    setTestError(null)
    try {
      await testConnection()
      setTestResult('success')
    } catch (e) {
      setTestResult('error')
      setTestError(e instanceof Error ? e.message : 'Connection failed')
    }
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">API Connection</h2>
      <div className="space-y-3">
        <div className="flex items-center gap-3">
          <label className="text-xs font-medium uppercase text-text-secondary w-12 shrink-0">URL</label>
          <span className="text-sm font-mono text-text-secondary bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 flex-1">
            {apiUrl}
          </span>
        </div>
        <div className="flex items-center gap-3">
          <label className="text-xs font-medium uppercase text-text-secondary w-12 shrink-0">Key</label>
          <span className="text-sm font-mono text-text-secondary bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 flex-1">
            {showKey ? key : maskedKey}
          </span>
          <button
            type="button"
            onClick={() => setShowKey(!showKey)}
            className="p-2 text-text-secondary hover:text-text transition-colors"
            title={showKey ? 'Hide' : 'Show'}
          >
            {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
          </button>
          <button
            type="button"
            onClick={handleTest}
            disabled={testResult === 'loading'}
            className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text disabled:opacity-50 flex items-center gap-2"
          >
            {testResult === 'loading' ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : testResult === 'success' ? (
              <Check className="w-3.5 h-3.5 text-success" />
            ) : testResult === 'error' ? (
              <X className="w-3.5 h-3.5 text-danger" />
            ) : null}
            Test
          </button>
        </div>
        {testResult === 'error' && testError && (
          <p className="text-xs text-danger ml-15">{testError}</p>
        )}
      </div>
    </div>
  )
}

function ServiceSection() {
  const { data, isLoading, error, refetch } = useServiceInfo()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading || !data) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Service</h2>
        <div className="space-y-2">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="h-5 w-64 bg-surface-alt rounded animate-pulse" />
          ))}
        </div>
      </div>
    )
  }

  const fields = [
    { label: 'Name', value: data.name },
    { label: 'Version', value: data.version },
    { label: 'L2 Network', value: data.settings?.ETH_L2_NETWORK ? 'Yes' : 'No' },
    { label: 'Reorg Blocks', value: String(data.settings?.ETH_REORG_BLOCKS ?? '-') },
  ]

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Service</h2>
      <div className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
        {fields.map((f) => (
          <div key={f.label} className="contents">
            <span className="text-xs font-medium uppercase text-text-secondary">{f.label}</span>
            <span className="text-sm text-text">{f.value}</span>
          </div>
        ))}
      </div>
    </div>
  )
}

function MasterCopiesSection() {
  const { data, isLoading, error, refetch } = useSingletons()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Master Copies</h2>
        <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Version</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">L2</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Block</th>
              </tr>
            </thead>
            <tbody>
              {Array.from({ length: 3 }).map((_, i) => (
                <tr key={i}>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-32 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-20 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-8 bg-surface-alt rounded animate-pulse mx-auto" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-24 bg-surface-alt rounded animate-pulse ml-auto" /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Master Copies</h2>
      {!data?.length ? (
        <p className="text-sm text-text-secondary">No master copies found.</p>
      ) : (
        <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Version</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">L2</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Last Indexed Block</th>
              </tr>
            </thead>
            <tbody>
              {data.map((singleton) => (
                <tr key={singleton.address} className="hover:bg-primary/5 transition-colors">
                  <td className="px-4 py-3 text-sm border-t border-primary/10">
                    <Address value={singleton.address} />
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-text">
                    {singleton.version || '-'}
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-center">
                    {singleton.l2 ? (
                      <span className="inline-block w-2 h-2 rounded-full bg-primary" />
                    ) : (
                      <span className="text-text-secondary">-</span>
                    )}
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-right font-mono text-text-secondary">
                    {formatNumber(singleton.lastIndexedBlockNumber)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}

function DeploymentsSection() {
  const { data, isLoading, error, refetch } = useDeployments()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Deployments</h2>
        <div className="space-y-2">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="h-5 w-48 bg-surface-alt rounded animate-pulse" />
          ))}
        </div>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Deployments</h2>
      {!data?.length ? (
        <p className="text-sm text-text-secondary">No deployments found.</p>
      ) : (
        <div className="space-y-3">
          {data.map((deployment) => (
            <div key={deployment.version} className="bg-surface border border-primary/10 rounded-lg p-3">
              <span className="text-sm font-medium text-text">{deployment.version}</span>
              <span className="text-xs text-text-secondary ml-2">
                {deployment.contracts.map((c) => c.contractName).join(', ')}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
