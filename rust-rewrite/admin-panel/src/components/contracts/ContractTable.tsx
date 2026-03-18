import { useState } from 'react'
import { Pencil, Trash2, FileCode2 } from 'lucide-react'
import Address from '../shared/Address'
import EmptyState from '../shared/EmptyState'
import ErrorState from '../shared/ErrorState'
import Highlight from '../shared/Highlight'
import ConfirmDialog from '../shared/ConfirmDialog'
import { useContracts, useDeleteContract } from '../../api/contracts'
import type { Contract } from '../../api/contracts'

interface ContractTableProps {
  onEdit: (contract: Contract) => void
  onAdd: () => void
}

export default function ContractTable({ onEdit, onAdd }: ContractTableProps) {
  const [search, setSearch] = useState('')
  const [trustedFilter, setTrustedFilter] = useState<boolean | undefined>(undefined)
  const [deleteTarget, setDeleteTarget] = useState<Contract | null>(null)

  const { data, isLoading, error, refetch } = useContracts({
    search: search || undefined,
    trusted: trustedFilter,
  })
  const deleteMutation = useDeleteContract()

  async function handleDelete() {
    if (!deleteTarget) return
    await deleteMutation.mutateAsync(deleteTarget.address)
    setDeleteTarget(null)
  }

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  return (
    <>
      <div className="flex items-center gap-3 mb-4">
        <input
          type="text"
          placeholder="Search..."
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30 w-64"
        />
        <select
          value={trustedFilter === undefined ? '' : String(trustedFilter)}
          onChange={(e) => {
            const v = e.target.value
            setTrustedFilter(v === '' ? undefined : v === 'true')
          }}
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
        >
          <option value="">Trusted: All</option>
          <option value="true">Trusted: Yes</option>
          <option value="false">Trusted: No</option>
        </select>
      </div>

      {isLoading ? (
        <TableSkeleton />
      ) : !data?.results.length ? (
        <EmptyState
          icon={<FileCode2 className="w-8 h-8" />}
          title="No contracts registered."
          description="Add one to enable transaction decoding."
          action={{ label: '+ Add Contract', onClick: onAdd }}
        />
      ) : (
        <>
          <div className="bg-surface rounded-lg border border-primary/10 overflow-auto max-h-[70vh]">
            <table className="w-full">
              <thead>
                <tr className="bg-surface-alt sticky top-0 z-10">
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Name</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">ABI</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Trust</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Actions</th>
                </tr>
              </thead>
              <tbody>
                {data.results.map((contract) => (
                  <tr key={contract.address} className="group hover:bg-primary/5 transition-colors">
                    <td className="px-4 py-3 text-sm border-t border-primary/10">
                      <Address value={contract.address} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-text">
                      <Highlight text={contract.name} query={search} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10">
                      {contract.contractAbi ? (
                        <span className="inline-flex items-center gap-1.5 bg-primary/10 text-primary px-2 py-0.5 rounded text-xs">
                          <span className="inline-block w-1.5 h-1.5 rounded-full bg-primary" />
                          <span className="font-mono">#{contract.contractAbi.id}</span> {contract.contractAbi.description}
                        </span>
                      ) : (
                        <span className="text-text-secondary text-xs">No ABI</span>
                      )}
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-center">
                      {contract.trustedForDelegateCall ? (
                        <span className="inline-block w-2 h-2 rounded-full bg-primary" />
                      ) : (
                        <span className="text-text-secondary">-</span>
                      )}
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-right">
                      <div className="flex items-center justify-end gap-1">
                        <button
                          type="button"
                          onClick={() => onEdit(contract)}
                          className="p-1.5 text-text-secondary hover:text-text transition-colors rounded"
                          title="Edit"
                        >
                          <Pencil className="w-3.5 h-3.5" />
                        </button>
                        <button
                          type="button"
                          onClick={() => setDeleteTarget(contract)}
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
            {data.count} contract{data.count !== 1 ? 's' : ''}
          </p>
        </>
      )}

      <ConfirmDialog
        open={!!deleteTarget}
        title="Delete Contract"
        description={`Delete contract ${deleteTarget?.address ?? ''}? This cannot be undone.`}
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
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Name</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">ABI</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Trust</th>
            <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Actions</th>
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: 5 }).map((_, i) => (
            <tr key={i}>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-32 bg-surface-alt rounded animate-pulse" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-40 bg-surface-alt rounded animate-pulse" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-4 bg-surface-alt rounded-full animate-pulse mx-auto" />
              </td>
              <td className="px-4 py-3 border-t border-primary/10">
                <div className="h-4 w-4 bg-surface-alt rounded-full animate-pulse mx-auto" />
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
