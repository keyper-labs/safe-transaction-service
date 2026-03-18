import { useIndexersDetail } from '../../api/diagnostics'
import ErrorState from '../shared/ErrorState'
import KeyValue from '../shared/KeyValue'
import AlertMetric from '../shared/AlertMetric'
import { getStatusColor, getStatusLabel } from '../../lib/indexerStatus'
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

function BlocksReorgContent({ data }: { data: NonNullable<ReturnType<typeof useIndexersDetail>['data']> }) {
  const b = data.blocks
  const reorgRisk = b.unconfirmed > 0

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Blocks & Reorgs</h2>
      <div className="grid grid-cols-2 md:grid-cols-4 gap-3">
        <KeyValue label="Total Blocks" value={<span className="font-mono">{formatNumber(b.total)}</span>} />
        <KeyValue label="Confirmed" value={<span className="font-mono text-success">{formatNumber(b.confirmed)}</span>} />
        <AlertMetric
          label="Unconfirmed"
          value={formatNumber(b.unconfirmed)}
          severity={reorgRisk ? 'yellow' : 'neutral'}
          mono
        />
        <KeyValue label="Reorg Window" value={<span className="font-mono">{b.reorgWindow} blocks</span>} />
      </div>
      {reorgRisk && b.earliestUnconfirmed && (
        <div className="mt-3 bg-warning/10 border border-warning/20 rounded-lg px-4 py-2 text-sm text-warning">
          {b.unconfirmed} unconfirmed block{b.unconfirmed !== 1 ? 's' : ''} starting at block{' '}
          <span className="font-mono">{formatNumber(b.earliestUnconfirmed)}</span>.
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

function IndexerCursorsContent({ data }: { data: NonNullable<ReturnType<typeof useIndexersDetail>['data']> }) {
  // Anomaly-first: cursors with behind > 0 sort first
  const sortedCursors = [...data.indexingCursors].sort((a, b) => {
    if (a.behind > 0 && b.behind <= 0) return -1
    if (a.behind <= 0 && b.behind > 0) return 1
    return b.behind - a.behind
  })

  const sortedProxyFactories = [...data.proxyFactories].sort((a, b) => {
    if (a.behind > 0 && b.behind <= 0) return -1
    if (a.behind <= 0 && b.behind > 0) return 1
    return b.behind - a.behind
  })

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Indexer Cursors</h2>
      <p className="text-xs text-text-secondary mb-3">
        Chain head: <span className="font-mono text-text">{data.chainHead ? formatNumber(data.chainHead) : '\u2014'}</span>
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
            {sortedCursors.map((c) => (
              <tr key={`${c.indexingType}-${c.shardId}`} className="hover:bg-primary/5 transition-colors">
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-medium">{c.name}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right">{formatNumber(c.blockNumber)}</td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${getStatusColor(c.behind)}`}>{formatNumber(c.behind)}</td>
                <td className={`px-4 py-2.5 text-xs border-t border-primary/10 ${getStatusColor(c.behind)}`}>{getStatusLabel(c.behind)}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary font-mono text-right">{c.shardId}</td>
              </tr>
            ))}
            {sortedProxyFactories.map((pf) => (
              <tr key={pf.address} className="hover:bg-primary/5 transition-colors">
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-medium">
                  ProxyFactory
                  <span className="text-text-secondary text-xs ml-1 font-mono">{pf.address.slice(0, 8)}...</span>
                </td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text font-mono text-right">{pf.currentBlock ? formatNumber(pf.currentBlock) : '\u2014'}</td>
                <td className={`px-4 py-2.5 text-sm border-t border-primary/10 font-mono text-right ${getStatusColor(pf.behind)}`}>{formatNumber(pf.behind)}</td>
                <td className={`px-4 py-2.5 text-xs border-t border-primary/10 ${getStatusColor(pf.behind)}`}>{getStatusLabel(pf.behind)}</td>
                <td className="px-4 py-2.5 text-sm border-t border-primary/10 text-text-secondary text-right">{'\u2014'}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  )
}

export default function IndexingTab() {
  const { data, isLoading, error, refetch } = useIndexersDetail(15_000)

  if (error) return <ErrorState error={error} onRetry={() => refetch()} />
  if (isLoading || !data) return (
    <div className="space-y-8">
      <SectionSkeleton title="Blocks & Reorgs" rows={2} />
      <SectionSkeleton title="Indexer Cursors" rows={3} />
    </div>
  )

  const hasUnconfirmed = data.blocks.unconfirmed > 0

  // Anomaly-first: if unconfirmed blocks exist, BlocksReorg renders above cursors
  return (
    <div className="space-y-8">
      {hasUnconfirmed ? (
        <>
          <BlocksReorgContent data={data} />
          <div className="border-t border-primary/10" />
          <IndexerCursorsContent data={data} />
        </>
      ) : (
        <>
          <IndexerCursorsContent data={data} />
          <div className="border-t border-primary/10" />
          <BlocksReorgContent data={data} />
        </>
      )}
    </div>
  )
}
