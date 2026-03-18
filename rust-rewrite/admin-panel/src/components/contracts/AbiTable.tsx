import { useState } from 'react'
import { Pencil, Trash2, Code2 } from 'lucide-react'
import EmptyState from '../shared/EmptyState'
import ErrorState from '../shared/ErrorState'
import ConfirmDialog from '../shared/ConfirmDialog'
import { useContractAbis, useDeleteAbi } from '../../api/contracts'
import type { ContractAbi } from '../../api/contracts'

interface AbiTableProps {
  onEdit: (abi: ContractAbi) => void
  onAdd: () => void
}

export default function AbiTable({ onEdit, onAdd }: AbiTableProps) {
  const { data: abis, isLoading, error, refetch } = useContractAbis()
  const deleteMutation = useDeleteAbi()
  const [deleteTarget, setDeleteTarget] = useState<ContractAbi | null>(null)

  async function handleDelete() {
    if (!deleteTarget) return
    await deleteMutation.mutateAsync(deleteTarget.id)
    setDeleteTarget(null)
  }

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading) {
    return <TableSkeleton />
  }

  if (!abis?.length) {
    return (
      <EmptyState
        icon={<Code2 className="w-8 h-8" />}
        title="No ABIs registered."
        description="Add an ABI to enable contract decoding."
        action={{ label: '+ Add ABI', onClick: onAdd }}
      />
    )
  }

  return (
    <>
      <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt">
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">ID</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Description</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Relevance</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Functions</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Actions</th>
            </tr>
          </thead>
          <tbody>
            {abis.map((abi) => (
              <tr key={abi.id} className="group hover:bg-primary/5 transition-colors">
                <td className="px-4 py-3 text-sm border-t border-primary/10 font-mono text-text-secondary">
                  {abi.id}
                </td>
                <td className="px-4 py-3 text-sm border-t border-primary/10 text-text">
                  {abi.description}
                </td>
                <td className="px-4 py-3 text-sm border-t border-primary/10 text-text-secondary text-right">
                  {abi.relevance}
                </td>
                <td className="px-4 py-3 text-sm border-t border-primary/10 text-text-secondary text-right font-mono">
                  {Array.isArray(abi.abi) ? abi.abi.filter((e: unknown) => typeof e === 'object' && e !== null && 'type' in (e as Record<string, unknown>) && (e as Record<string, unknown>).type === 'function').length : 0}
                </td>
                <td className="px-4 py-3 text-sm border-t border-primary/10 text-right">
                  <div className="flex items-center justify-end gap-1">
                    <button
                      type="button"
                      onClick={() => onEdit(abi)}
                      className="p-1.5 text-text-secondary hover:text-text transition-colors rounded"
                      title="Edit"
                    >
                      <Pencil className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => setDeleteTarget(abi)}
                      className="p-1.5 text-text-secondary hover:text-danger transition-colors rounded"
                      title="Delete"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <p className="text-xs text-text-secondary mt-2">
        {abis.length} ABI{abis.length !== 1 ? 's' : ''}
      </p>

      <ConfirmDialog
        open={!!deleteTarget}
        title="Delete ABI"
        description={`Delete ABI "${deleteTarget?.description ?? ''}"? This cannot be undone.`}
        confirmText="Delete"
        destructive
        onConfirm={handleDelete}
        onCancel={() => setDeleteTarget(null)}
      />
    </>
  )
}

function TableSkeleton() {
  return (
    <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
      <table className="w-full">
        <thead>
          <tr className="bg-surface-alt">
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">ID</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Description</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Relevance</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Functions</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Actions</th>
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: 5 }).map((_, i) => (
            <tr key={i}>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-8 bg-surface-alt rounded animate-pulse" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-48 bg-surface-alt rounded animate-pulse" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-8 bg-surface-alt rounded animate-pulse ml-auto" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-8 bg-surface-alt rounded animate-pulse ml-auto" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-16 bg-surface-alt rounded animate-pulse ml-auto" />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
