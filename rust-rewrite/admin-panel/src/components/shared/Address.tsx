import { useState, useCallback } from 'react'
import { Copy, Check } from 'lucide-react'

interface AddressProps {
  value: string
  className?: string
}

export default function Address({ value, className = '' }: AddressProps) {
  const [copied, setCopied] = useState(false)

  const truncated = value.length > 10
    ? `${value.slice(0, 6)}...${value.slice(-4)}`
    : value

  const handleCopy = useCallback(async () => {
    await navigator.clipboard.writeText(value)
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }, [value])

  return (
    <button
      type="button"
      onClick={handleCopy}
      title={value}
      className={`inline-flex items-center gap-1.5 font-mono text-sm text-text-secondary hover:text-text transition-colors cursor-pointer bg-transparent border-none p-0 ${className}`}
    >
      <span>{truncated}</span>
      {copied ? (
        <Check className="w-3.5 h-3.5 text-success" />
      ) : (
        <Copy className="w-3.5 h-3.5 opacity-0 group-hover:opacity-100 transition-opacity" />
      )}
    </button>
  )
}
