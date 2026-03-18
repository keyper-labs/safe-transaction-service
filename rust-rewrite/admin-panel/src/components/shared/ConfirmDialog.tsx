import { useState, useEffect, useRef } from 'react'
import { X } from 'lucide-react'

interface ConfirmDialogProps {
  open: boolean
  title: string
  description: string
  confirmText?: string
  typeToConfirm?: string
  onConfirm: () => void
  onCancel: () => void
  destructive?: boolean
}

export default function ConfirmDialog({
  open,
  title,
  description,
  confirmText = 'Confirm',
  typeToConfirm,
  onConfirm,
  onCancel,
  destructive = false,
}: ConfirmDialogProps) {
  const [inputValue, setInputValue] = useState('')
  const inputRef = useRef<HTMLInputElement>(null)

  const canConfirm = typeToConfirm ? inputValue === typeToConfirm : true

  useEffect(() => {
    if (open) {
      setInputValue('')
      if (typeToConfirm) {
        setTimeout(() => inputRef.current?.focus(), 100)
      }
    }
  }, [open, typeToConfirm])

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (!open) return
      if (e.key === 'Escape') {
        onCancel()
      }
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [open, onCancel])

  if (!open) return null

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div className="fixed inset-0 bg-black/60" onClick={onCancel} />
      <div className="relative bg-surface border border-primary/10 rounded-lg p-6 w-full max-w-md shadow-lg z-10">
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-text">{title}</h2>
          <button
            type="button"
            onClick={onCancel}
            className="text-text-secondary hover:text-text transition-colors p-1"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        <p className="text-sm text-text-secondary mb-4">{description}</p>

        {typeToConfirm && (
          <div className="mb-4">
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Type <span className="font-mono text-text">{typeToConfirm}</span> to confirm
            </label>
            <input
              ref={inputRef}
              type="text"
              value={inputValue}
              onChange={(e) => setInputValue(e.target.value)}
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none focus:border-primary/30"
              placeholder={typeToConfirm}
            />
          </div>
        )}

        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={!canConfirm}
            className={`rounded-lg px-4 py-2 text-sm font-semibold transition-colors disabled:opacity-40 disabled:cursor-not-allowed ${
              destructive
                ? 'bg-danger/10 text-danger border border-danger/20 hover:bg-danger/20'
                : 'bg-primary text-black hover:bg-primary/90'
            }`}
          >
            {confirmText}
          </button>
        </div>
      </div>
    </div>
  )
}
