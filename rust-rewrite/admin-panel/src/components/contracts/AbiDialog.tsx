import { useState, useEffect } from 'react'
import { useForm } from 'react-hook-form'
import { X } from 'lucide-react'
import { useCreateAbi, useUpdateAbi } from '../../api/contracts'
import type { ContractAbi } from '../../api/contracts'

interface AbiFormValues {
  description: string
  relevance: number
  abi: string
}

interface AbiDialogProps {
  open: boolean
  abi?: ContractAbi | null
  onClose: () => void
  onSuccess: () => void
}

export default function AbiDialog({ open, abi, onClose, onSuccess }: AbiDialogProps) {
  const isEdit = !!abi
  const createMutation = useCreateAbi()
  const updateMutation = useUpdateAbi()
  const [error, setError] = useState<string | null>(null)

  const {
    register,
    handleSubmit,
    reset,
    formState: { errors, isSubmitting },
  } = useForm<AbiFormValues>({
    defaultValues: {
      description: '',
      relevance: 100,
      abi: '[]',
    },
  })

  useEffect(() => {
    if (open) {
      setError(null)
      if (abi) {
        reset({
          description: abi.description,
          relevance: abi.relevance,
          abi: JSON.stringify(abi.abi, null, 2),
        })
      } else {
        reset({ description: '', relevance: 100, abi: '[]' })
      }
    }
  }, [open, abi, reset])

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (!open) return
      if (e.key === 'Escape') onClose()
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [open, onClose])

  async function onSubmit(values: AbiFormValues) {
    setError(null)
    let parsedAbi: unknown[]
    try {
      parsedAbi = JSON.parse(values.abi)
      if (!Array.isArray(parsedAbi)) throw new Error('ABI must be a JSON array')
    } catch {
      setError('Invalid JSON: ABI must be a valid JSON array')
      return
    }

    try {
      const payload = {
        description: values.description,
        relevance: Number(values.relevance),
        abi: parsedAbi,
      }
      if (isEdit && abi) {
        await updateMutation.mutateAsync({ id: abi.id, ...payload })
      } else {
        await createMutation.mutateAsync(payload)
      }
      onSuccess()
      onClose()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'An error occurred')
    }
  }

  if (!open) return null

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center">
      <div className="fixed inset-0 bg-black/60" onClick={onClose} />
      <div className="relative bg-surface border border-primary/10 rounded-lg p-6 w-full max-w-lg z-10">
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-text">
            {isEdit ? 'Edit ABI' : 'Add ABI'}
          </h2>
          <button type="button" onClick={onClose} className="text-text-secondary hover:text-text transition-colors p-1">
            <X className="w-4 h-4" />
          </button>
        </div>

        {error && (
          <div className="bg-danger/10 border border-danger/20 rounded-lg px-3 py-2 text-sm text-danger mb-4">
            {error}
          </div>
        )}

        <form onSubmit={handleSubmit(onSubmit)} className="space-y-4">
          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Description *
            </label>
            <input
              {...register('description', { required: 'Description is required' })}
              placeholder="ABI description"
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
            {errors.description && (
              <p className="text-xs text-danger mt-1">{errors.description.message}</p>
            )}
          </div>

          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Relevance
            </label>
            <input
              type="number"
              {...register('relevance', { valueAsNumber: true, min: 0, max: 100 })}
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
          </div>

          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              ABI JSON *
            </label>
            <textarea
              {...register('abi', { required: 'ABI JSON is required' })}
              rows={10}
              placeholder="[...]"
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none focus:border-primary/30 resize-y"
            />
            {errors.abi && (
              <p className="text-xs text-danger mt-1">{errors.abi.message}</p>
            )}
          </div>

          <div className="flex justify-end gap-2 pt-2">
            <button
              type="button"
              onClick={onClose}
              className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={isSubmitting}
              className="bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-primary/90 disabled:opacity-50"
            >
              {isSubmitting ? 'Saving...' : 'Save'}
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
