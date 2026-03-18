import { useState, useEffect, useMemo } from 'react'
import { useForm } from 'react-hook-form'
import { X, AlignLeft, CheckCircle, XCircle } from 'lucide-react'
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

interface AbiValidation {
  valid: boolean
  message: string
  functions: number
  events: number
  total: number
}

function validateAbiJson(raw: string): AbiValidation {
  if (!raw.trim()) return { valid: false, message: 'Empty', functions: 0, events: 0, total: 0 }
  try {
    const parsed = JSON.parse(raw)
    if (!Array.isArray(parsed)) return { valid: false, message: 'Must be a JSON array', functions: 0, events: 0, total: 0 }
    if (parsed.length === 0) return { valid: true, message: 'Empty array (no entries)', functions: 0, events: 0, total: 0 }

    const functions = parsed.filter((e: { type?: string }) => e.type === 'function').length
    const events = parsed.filter((e: { type?: string }) => e.type === 'event').length
    const total = parsed.length

    // Validate each entry has a 'type' field
    const missingType = parsed.filter((e: { type?: string }) => !e.type)
    if (missingType.length > 0) {
      return { valid: false, message: `${missingType.length} entries missing 'type' field`, functions, events, total }
    }

    return { valid: true, message: `${functions} function${functions !== 1 ? 's' : ''}, ${events} event${events !== 1 ? 's' : ''}, ${total} total`, functions, events, total }
  } catch (e) {
    return { valid: false, message: e instanceof SyntaxError ? e.message : 'Invalid JSON', functions: 0, events: 0, total: 0 }
  }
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
    watch,
    setValue,
    formState: { errors, isSubmitting },
  } = useForm<AbiFormValues>({
    defaultValues: {
      description: '',
      relevance: 100,
      abi: '[]',
    },
  })

  const abiValue = watch('abi')
  const validation = useMemo(() => validateAbiJson(abiValue), [abiValue])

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

  function handleFormat() {
    try {
      const parsed = JSON.parse(abiValue)
      setValue('abi', JSON.stringify(parsed, null, 2))
    } catch {
      // Can't format invalid JSON — do nothing
    }
  }

  function handleMinify() {
    try {
      const parsed = JSON.parse(abiValue)
      setValue('abi', JSON.stringify(parsed))
    } catch {
      // Can't minify invalid JSON
    }
  }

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
              placeholder="e.g. Safe MultiSendCallOnly"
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
              {...register('relevance', { valueAsNumber: true, min: 0, max: 32767 })}
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
          </div>

          <div>
            <div className="flex items-center justify-between mb-1.5">
              <label className="text-xs font-medium uppercase text-text-secondary">
                ABI JSON *
              </label>
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={handleFormat}
                  disabled={!validation.valid}
                  className="text-xs text-text-secondary hover:text-primary transition-colors disabled:opacity-30 disabled:cursor-not-allowed flex items-center gap-1 px-2 py-0.5 rounded border border-primary/10 hover:border-primary/20"
                  title="Format JSON (pretty-print)"
                >
                  <AlignLeft className="w-3 h-3" />
                  Format
                </button>
                <button
                  type="button"
                  onClick={handleMinify}
                  disabled={!validation.valid}
                  className="text-xs text-text-secondary hover:text-primary transition-colors disabled:opacity-30 disabled:cursor-not-allowed px-2 py-0.5 rounded border border-primary/10 hover:border-primary/20"
                  title="Minify JSON (single line)"
                >
                  Minify
                </button>
              </div>
            </div>

            <textarea
              {...register('abi', { required: 'ABI JSON is required' })}
              rows={12}
              placeholder='[{"name":"multiSend","type":"function","inputs":[...],"outputs":[],"stateMutability":"payable"}]'
              className={`w-full bg-surface-alt border rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none resize-y leading-relaxed ${
                abiValue && !validation.valid
                  ? 'border-danger/50 focus:border-danger'
                  : validation.valid && abiValue !== '[]'
                    ? 'border-success/30 focus:border-success'
                    : 'border-primary/10 focus:border-primary/30'
              }`}
            />

            {/* Validation status */}
            <div className="flex items-center gap-1.5 mt-1.5">
              {abiValue && abiValue !== '[]' && (
                <>
                  {validation.valid ? (
                    <CheckCircle className="w-3.5 h-3.5 text-success shrink-0" />
                  ) : (
                    <XCircle className="w-3.5 h-3.5 text-danger shrink-0" />
                  )}
                  <span className={`text-xs ${validation.valid ? 'text-success' : 'text-danger'}`}>
                    {validation.message}
                  </span>
                </>
              )}
            </div>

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
              disabled={isSubmitting || !validation.valid}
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
