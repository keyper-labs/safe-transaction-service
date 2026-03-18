import { useState, useEffect } from 'react'
import { useForm, Controller } from 'react-hook-form'
import { X } from 'lucide-react'
import { useContractAbis, useCreateContract, useUpdateContract } from '../../api/contracts'
import type { Contract } from '../../api/contracts'
import AddressInput, { ETH_ADDRESS_REGEX } from '../shared/AddressInput'

interface ContractFormValues {
  address: string
  name: string
  displayName: string
  abiId: string
  trustedForDelegateCall: boolean
}

interface ContractDialogProps {
  open: boolean
  contract?: Contract | null
  onClose: () => void
  onSuccess: () => void
}

export default function ContractDialog({ open, contract, onClose, onSuccess }: ContractDialogProps) {
  const isEdit = !!contract
  const { data: abis } = useContractAbis()
  const createMutation = useCreateContract()
  const updateMutation = useUpdateContract()
  const [error, setError] = useState<string | null>(null)

  const {
    register,
    handleSubmit,
    reset,
    control,
    formState: { errors, isSubmitting },
  } = useForm<ContractFormValues>({
    defaultValues: {
      address: '',
      name: '',
      displayName: '',
      abiId: '',
      trustedForDelegateCall: false,
    },
  })

  useEffect(() => {
    if (open) {
      setError(null)
      if (contract) {
        reset({
          address: contract.address,
          name: contract.name,
          displayName: contract.displayName || '',
          abiId: contract.contractAbi?.id?.toString() ?? '',
          trustedForDelegateCall: contract.trustedForDelegateCall,
        })
      } else {
        reset({
          address: '',
          name: '',
          displayName: '',
          abiId: '',
          trustedForDelegateCall: false,
        })
      }
    }
  }, [open, contract, reset])

  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      if (!open) return
      if (e.key === 'Escape') onClose()
    }
    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [open, onClose])

  async function onSubmit(values: ContractFormValues) {
    setError(null)
    try {
      const payload = {
        address: values.address,
        name: values.name,
        displayName: values.displayName || undefined,
        abiId: values.abiId ? Number(values.abiId) : null,
        trustedForDelegateCall: values.trustedForDelegateCall,
      }
      if (isEdit) {
        await updateMutation.mutateAsync(payload)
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
      <div className="relative bg-surface border border-primary/10 rounded-lg p-6 w-full max-w-md z-10">
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-text">
            {isEdit ? 'Edit Contract' : 'Add Contract'}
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
              Address *
            </label>
            {isEdit ? (
              <input
                {...register('address')}
                disabled
                className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none opacity-50"
              />
            ) : (
              <Controller
                name="address"
                control={control}
                rules={{
                  required: 'Address is required',
                  pattern: { value: ETH_ADDRESS_REGEX, message: 'Invalid Ethereum address' },
                }}
                render={({ field }) => (
                  <AddressInput
                    value={field.value}
                    onChange={field.onChange}
                    error={errors.address?.message}
                  />
                )}
              />
            )}
          </div>

          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Name *
            </label>
            <input
              {...register('name', { required: 'Name is required' })}
              placeholder="Contract name"
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
            {errors.name && (
              <p className="text-xs text-danger mt-1">{errors.name.message}</p>
            )}
          </div>

          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Display Name
            </label>
            <input
              {...register('displayName')}
              placeholder="Optional display name"
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
          </div>

          <div>
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              ABI
            </label>
            <select
              {...register('abiId')}
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            >
              <option value="">None</option>
              {abis?.map((abi) => (
                <option key={abi.id} value={abi.id}>
                  {abi.description} (#{abi.id})
                </option>
              ))}
            </select>
          </div>

          <div className="flex items-center gap-2">
            <input
              type="checkbox"
              {...register('trustedForDelegateCall')}
              id="trustedForDelegateCall"
              className="rounded border-primary/20 bg-surface-alt"
            />
            <label htmlFor="trustedForDelegateCall" className="text-sm text-text-secondary">
              Trusted for delegate call
            </label>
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
