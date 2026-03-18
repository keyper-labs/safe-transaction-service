import { useRpcHealth, useDbStats } from '../../api/diagnostics'
import ErrorState from '../shared/ErrorState'
import KeyValue from '../shared/KeyValue'
import { formatNumber, formatBytes } from '../../lib/utils'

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

function RpcHealthContent() {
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
      <div className="bg-surface rounded-lg border border-primary/10 overflow-auto max-h-[70vh]">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt sticky top-0 z-10">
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
                  {ep.blockNumber != null ? formatNumber(ep.blockNumber) : '\u2014'}
                </td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${ep.latencyMs > 2000 ? 'text-danger' : ep.latencyMs > 500 ? 'text-warning' : 'text-text-secondary'}`}>
                  {ep.latencyMs}ms
                </td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">
                  {ep.chainId ?? '\u2014'}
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

function DatabaseContent() {
  const { data, isLoading, error, refetch } = useDbStats(30_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return <SectionSkeleton title="Database" rows={4} />

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Database</h2>
      <div className="flex items-baseline gap-8 mb-4">
        <KeyValue label="Database Size" value={<span className="font-mono">{formatBytes(data.dbSize)}</span>} />
        <KeyValue label="Active Connections" value={<span className="font-mono">{String(data.activeConnections)}</span>} />
      </div>
      {data.tables.length > 0 && (
        <div className="bg-surface rounded-lg border border-primary/10 overflow-auto max-h-[70vh]">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt sticky top-0 z-10">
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

export default function InfrastructureTab() {
  const { data: rpcData } = useRpcHealth(30_000)

  // Anomaly-first: if any RPC endpoint is unhealthy, RPC section renders above DB section
  const anyUnhealthy = rpcData?.endpoints?.some((ep) => !ep.healthy) ?? false

  return (
    <div className="space-y-8">
      {anyUnhealthy ? (
        <>
          <RpcHealthContent />
          <div className="border-t border-primary/10" />
          <DatabaseContent />
        </>
      ) : (
        <>
          <DatabaseContent />
          <div className="border-t border-primary/10" />
          <RpcHealthContent />
        </>
      )}
    </div>
  )
}
