import type { IndexerStatus } from '../api/jobs'

export type OverallStatus = 'green' | 'yellow' | 'red'

export function getStatusColor(behind: number): string {
  if (behind <= 0) return 'text-success'
  if (behind <= 100) return 'text-warning'
  return 'text-danger'
}

export function getStatusLabel(behind: number): string {
  if (behind <= 0) return 'Synced'
  if (behind > 10_000) return 'Stalled'
  return 'Behind'
}

export function getOverallStatus(indexers: IndexerStatus[]): OverallStatus {
  if (indexers.some((i) => i.behind > 10_000 || i.status === 'stalled')) return 'red'
  if (indexers.some((i) => i.behind > 100 || i.status === 'behind')) return 'yellow'
  return 'green'
}

export function statusBadge(status: IndexerStatus['status']) {
  switch (status) {
    case 'synced':
      return { bg: 'bg-success/10 text-success', label: 'Synced' }
    case 'behind':
      return { bg: 'bg-warning/10 text-warning', label: 'Behind' }
    case 'stalled':
      return { bg: 'bg-danger/10 text-danger', label: 'Stalled' }
  }
}
