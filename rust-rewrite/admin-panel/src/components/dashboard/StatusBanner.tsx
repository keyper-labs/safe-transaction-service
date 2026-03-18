import { Link } from 'react-router-dom'
import type { IndexerStatus } from '../../api/jobs'
import StatusDot from '../shared/StatusDot'
import { formatNumber, formatBlock } from '../../lib/utils'
import { getOverallStatus } from '../../lib/indexerStatus'

interface StatusBannerProps {
  indexers: IndexerStatus[]
  safes: number
  chainHead: number
  transactionCount: number
}

const statusConfig = {
  green: {
    label: 'All systems operational',
    bg: 'bg-success/10 border-success/20',
    dot: 'green' as const,
  },
  yellow: {
    label: 'Indexing behind',
    bg: 'bg-warning/10 border-warning/20',
    dot: 'yellow' as const,
  },
  red: {
    label: 'Indexer stalled',
    bg: 'bg-danger/10 border-danger/20',
    dot: 'red' as const,
  },
}

export default function StatusBanner({ indexers, safes, chainHead, transactionCount }: StatusBannerProps) {
  const status = getOverallStatus(indexers)
  const config = statusConfig[status]
  const behindIndexers = indexers.filter((i) => i.behind > 0)

  return (
    <div className={`rounded-lg border p-4 mb-6 ${config.bg}`}>
      <div className="flex items-center gap-2">
        <StatusDot color={config.dot} />
        <span className="text-sm font-medium text-text">{config.label}</span>
      </div>
      <p className="text-sm text-text-secondary mt-1">
        {formatNumber(safes)} Safes &middot; {formatNumber(transactionCount)} txs &middot; Block {formatBlock(chainHead, true)}
      </p>

      {status !== 'green' && behindIndexers.length > 0 && (
        <div className="mt-2 space-y-1">
          {behindIndexers.map((i) => (
            <Link
              key={i.name}
              to={`/jobs?reindex=${i.name}`}
              className="block text-xs text-text-secondary hover:text-primary hover:underline"
            >
              {i.name}: {formatNumber(i.behind)} blocks behind
            </Link>
          ))}
        </div>
      )}
    </div>
  )
}
