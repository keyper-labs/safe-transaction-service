import { AlertTriangle } from 'lucide-react'

interface ErrorStateProps {
  error: Error | string
  onRetry?: () => void
}

export default function ErrorState({ error, onRetry }: ErrorStateProps) {
  const message = typeof error === 'string' ? error : error.message

  return (
    <div className="flex flex-col items-center justify-center py-16 text-center">
      <div className="bg-danger/10 rounded-lg p-3 mb-4">
        <AlertTriangle className="w-6 h-6 text-danger" />
      </div>
      <h3 className="text-sm font-medium text-danger mb-1">Something went wrong</h3>
      <p className="text-sm text-text-secondary mb-4 max-w-md">{message}</p>
      {onRetry && (
        <button
          type="button"
          onClick={onRetry}
          className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text"
        >
          Retry
        </button>
      )}
    </div>
  )
}
