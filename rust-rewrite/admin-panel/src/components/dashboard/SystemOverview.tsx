import type { JobsResponse } from '../../api/jobs'
import type { RpcInfo } from '../../api/diagnostics'
import { formatNumber, formatBlock } from '../../lib/utils'
import { getStatusColor, statusBadge } from '../../lib/indexerStatus'

interface SystemOverviewProps {
  jobs: JobsResponse
  rpc?: RpcInfo | null
  showOnlyUnhealthy?: boolean
}

export default function SystemOverview({ jobs, rpc, showOnlyUnhealthy }: SystemOverviewProps) {
  const visibleIndexers = showOnlyUnhealthy
    ? jobs.indexers.filter((indexer) => indexer.behind > 0)
    : jobs.indexers

  return (
    <div className="space-y-6">
      {/* Indexers Table */}
      {visibleIndexers.length > 0 && (
        <section>
          <h2 className="text-xs font-medium uppercase text-text-secondary mb-2">Indexers</h2>
          <div className="bg-surface rounded-lg border border-primary/10">
            <table className="w-full">
              <thead>
                <tr className="bg-surface-alt">
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Name</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Block</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Status</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Behind</th>
                </tr>
              </thead>
              <tbody>
                {visibleIndexers.map((indexer) => {
                  const badge = statusBadge(indexer.status)
                  return (
                    <tr key={indexer.name} className="border-t border-primary/10 hover:bg-primary/5 transition-colors">
                      <td className="px-4 py-3 text-sm">{indexer.name}</td>
                      <td className="px-4 py-3 text-sm text-right font-mono">{formatBlock(indexer.currentBlock)}</td>
                      <td className="px-4 py-3 text-sm">
                        <span className={`inline-flex items-center rounded px-2 py-0.5 text-xs font-medium ${badge.bg}`}>
                          {badge.label}
                        </span>
                      </td>
                      <td className={`px-4 py-3 text-sm text-right font-mono ${getStatusColor(indexer.behind)}`}>
                        {formatNumber(indexer.behind)}
                      </td>
                    </tr>
                  )
                })}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {/* Database Counts */}
      <section>
        <h2 className="text-xs font-medium uppercase text-text-secondary mb-2">Database</h2>
        <div className="bg-surface border border-primary/10 rounded-lg p-4">
          <p className="text-sm text-text">
            Safes: {formatNumber(jobs.counts.safes)} &middot;{' '}
            Txs: {formatNumber(jobs.counts.transactions)} &middot;{' '}
            Tokens: {formatNumber(jobs.counts.tokens)}
          </p>
          <p className="text-sm text-text-secondary mt-1">
            Contracts: {formatNumber(jobs.counts.contracts)} &middot;{' '}
            ABIs: {formatNumber(jobs.counts.abis)}
          </p>
        </div>
      </section>

      {/* RPC Health */}
      {rpc && (
        <section>
          <h2 className="text-xs font-medium uppercase text-text-secondary mb-2">RPC</h2>
          <div className="bg-surface border border-primary/10 rounded-lg p-4">
            <p className="text-sm font-mono text-text-secondary">{rpc.nodeUrl}</p>
            <p className="text-sm text-text mt-1">
              Block: {formatBlock(rpc.blockNumber)} &middot;{' '}
              Syncing: {rpc.syncing ? 'yes' : 'no'}
            </p>
          </div>
        </section>
      )}
    </div>
  )
}
