import { useState, useEffect } from 'react'
import { CheckCircle, XCircle } from 'lucide-react'

const ETH_ADDRESS_REGEX = /^0x[a-fA-F0-9]{40}$/

interface AddressInputProps {
  value: string
  onChange: (value: string) => void
  placeholder?: string
  error?: string
}

function validateAddress(value: string): { valid: boolean; message: string } | null {
  if (!value) return null
  if (!value.startsWith('0x')) return { valid: false, message: 'Must start with 0x' }
  if (value.length > 2 && !/^0x[a-fA-F0-9]*$/.test(value)) return { valid: false, message: 'Invalid hex characters' }
  if (value.length > 42) return { valid: false, message: 'Too long (42 chars max)' }
  if (value.length === 42 && ETH_ADDRESS_REGEX.test(value)) return { valid: true, message: 'Valid address' }
  if (value.length > 2 && value.length < 42) return { valid: false, message: `${42 - value.length} more chars needed` }
  return null
}

export default function AddressInput({ value, onChange, placeholder, error }: AddressInputProps) {
  const [touched, setTouched] = useState(false)
  const validation = touched ? validateAddress(value) : null
  const showError = error || (validation && !validation.valid)
  const showSuccess = validation?.valid && !error

  // Reset touched when value is cleared externally
  useEffect(() => {
    if (!value) setTouched(false)
  }, [value])

  return (
    <div>
      <div className="relative">
        <input
          value={value}
          onChange={(e) => {
            setTouched(true)
            onChange(e.target.value)
          }}
          onBlur={() => setTouched(true)}
          placeholder={placeholder ?? '0x...'}
          className={`w-full bg-surface-alt border rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none pr-8 ${
            showError
              ? 'border-danger/50 focus:border-danger'
              : showSuccess
                ? 'border-success/50 focus:border-success'
                : 'border-primary/10 focus:border-primary/30'
          }`}
        />
        {showSuccess && (
          <CheckCircle className="absolute right-2.5 top-1/2 -translate-y-1/2 w-4 h-4 text-success" />
        )}
        {showError && value && (
          <XCircle className="absolute right-2.5 top-1/2 -translate-y-1/2 w-4 h-4 text-danger" />
        )}
      </div>
      {(error || (validation && !validation.valid)) && (
        <p className="text-xs text-danger mt-1">
          {error || validation?.message}
        </p>
      )}
    </div>
  )
}

export { ETH_ADDRESS_REGEX }
