import { useState } from 'react'
import { useReprocessSafes } from '../../api/jobs'
import ConfirmDialog from '../shared/ConfirmDialog'
import { addOperation } from './OperationLog'

export default function ReprocessForm() {
  const [mode, setMode] = useState<'all' | 'specific'>('all')
  const [addresses, setAddresses] = useState('')
  const [showConfirm, setShowConfirm] = useState(false)
  const reprocess = useReprocessSafes()

  function handleClick() {
    setShowConfirm(true)
  }

  function handleConfirm() {
    setShowConfirm(false)

    const parsedAddresses = mode === 'specific'
      ? addresses
          .split(/[,\n]/)
          .map((a) => a.trim())
          .filter((a) => /^0x[a-fA-F0-9]{40}$/.test(a))
      : undefined

    const desc = mode === 'all'
      ? 'Reprocess all Safes'
      : `Reprocess ${parsedAddresses?.length ?? 0} specific Safes`

    reprocess.mutate(parsedAddresses, {
      onSuccess: (data) => {
        addOperation(desc, 'OK', data.detail)
      },
      onError: (err) => {
        addOperation(desc, 'Error', err.message)
      },
    })
  }

  return (
    <>
      <div className="border-l-4 border-danger bg-danger/5 rounded-r-lg p-4">
        <h2 className="text-sm font-bold text-danger mb-2">Danger Zone</h2>
        <p className="text-sm text-text-secondary mb-1">Reprocess SafeStatus</p>
        <p className="text-xs text-text-secondary mb-4">
          Deletes all SafeStatus rows and rebuilds from decoded transactions. Takes 30-60 minutes.
        </p>

        <div className="space-y-2 mb-4">
          <label className="flex items-center gap-2 text-sm text-text cursor-pointer">
            <input
              type="radio"
              name="reprocess-mode"
              checked={mode === 'all'}
              onChange={() => setMode('all')}
              className="accent-primary"
            />
            All Safes
          </label>
          <label className="flex items-center gap-2 text-sm text-text cursor-pointer">
            <input
              type="radio"
              name="reprocess-mode"
              checked={mode === 'specific'}
              onChange={() => setMode('specific')}
              className="accent-primary"
            />
            Specific addresses
          </label>

          {mode === 'specific' && (
            <textarea
              value={addresses}
              onChange={(e) => setAddresses(e.target.value)}
              placeholder="0x1234..., 0x5678..."
              rows={3}
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none focus:border-primary/30 ml-6"
            />
          )}
        </div>

        <button
          type="button"
          onClick={handleClick}
          disabled={reprocess.isPending || (mode === 'specific' && addresses.trim() === '')}
          className="bg-danger/10 text-danger border border-danger/20 rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-danger/20 disabled:opacity-40 disabled:cursor-not-allowed"
        >
          {reprocess.isPending ? 'Reprocessing...' : 'Reprocess SafeStatus'}
        </button>
      </div>

      <ConfirmDialog
        open={showConfirm}
        title="Reprocess SafeStatus"
        description="This will delete all SafeStatus rows and rebuild from decoded transactions. This operation takes 30-60 minutes. Type REPROCESS to confirm."
        confirmText="Confirm"
        typeToConfirm="REPROCESS"
        destructive
        onConfirm={handleConfirm}
        onCancel={() => setShowConfirm(false)}
      />
    </>
  )
}
