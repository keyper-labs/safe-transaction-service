import { useState, useEffect } from 'react'
import { CheckCircle, XCircle, Loader2 } from 'lucide-react'
import { useReindexSafeEvents, useReindexErc20 } from '../../api/jobs'
import { addOperation } from './OperationLog'

type FeedbackState = null | { type: 'success'; message: string } | { type: 'error'; message: string }

interface ReindexRowProps {
  label: string
  onSubmit: (block: number) => void
  isPending: boolean
  feedback: FeedbackState
  highlight?: boolean
  initialBlock?: number
}

function ReindexRow({ label, onSubmit, isPending, feedback, highlight, initialBlock }: ReindexRowProps) {
  const [value, setValue] = useState(initialBlock !== undefined ? String(initialBlock) : '')
  const [showRing, setShowRing] = useState(highlight ?? false)

  useEffect(() => {
    if (highlight) {
      setShowRing(true)
      const timer = setTimeout(() => setShowRing(false), 3000)
      return () => clearTimeout(timer)
    }
  }, [highlight])

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    const block = parseInt(value, 10)
    if (isNaN(block) || block < 0) return
    onSubmit(block)
  }

  return (
    <div className={`space-y-2 rounded-lg p-2 transition-all ${showRing ? 'ring-2 ring-primary/30' : ''}`}>
      <form onSubmit={handleSubmit} className="flex items-center gap-3">
        <label className="text-sm text-text-secondary w-44 shrink-0">{label} from block:</label>
        <input
          type="number"
          min="0"
          value={value}
          onChange={(e) => setValue(e.target.value)}
          placeholder="0"
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono w-36 focus:outline-none focus:border-primary/30"
        />
        <button
          type="submit"
          disabled={isPending || value === ''}
          className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text disabled:opacity-40 disabled:cursor-not-allowed flex items-center gap-2"
        >
          {isPending && <Loader2 className="w-3.5 h-3.5 animate-spin" />}
          {isPending ? 'Reindexing...' : 'Reindex'}
        </button>
      </form>

      {feedback && (
        <div className={`flex items-center gap-2 ml-[11.5rem] text-xs ${
          feedback.type === 'success' ? 'text-success' : 'text-danger'
        }`}>
          {feedback.type === 'success'
            ? <CheckCircle className="w-3.5 h-3.5 shrink-0" />
            : <XCircle className="w-3.5 h-3.5 shrink-0" />
          }
          <span>{feedback.message}</span>
        </div>
      )}
    </div>
  )
}

interface ReindexFormProps {
  highlightType?: string
  initialBlock?: number
}

export default function ReindexForm({ highlightType, initialBlock }: ReindexFormProps) {
  const safeEvents = useReindexSafeEvents()
  const erc20 = useReindexErc20()
  const [seFeedback, setSeFeedback] = useState<FeedbackState>(null)
  const [erc20Feedback, setErc20Feedback] = useState<FeedbackState>(null)

  function handleSafeEvents(fromBlock: number) {
    setSeFeedback(null)
    safeEvents.mutate(fromBlock, {
      onSuccess: (data) => {
        addOperation(`Reindex SafeEvents from block ${fromBlock}`, 'OK', data.detail)
        setSeFeedback({ type: 'success', message: data.detail })
        setTimeout(() => setSeFeedback(null), 8000)
      },
      onError: (err) => {
        addOperation(`Reindex SafeEvents from block ${fromBlock}`, 'Error', err.message)
        setSeFeedback({ type: 'error', message: err.message })
        setTimeout(() => setSeFeedback(null), 8000)
      },
    })
  }

  function handleErc20(fromBlock: number) {
    setErc20Feedback(null)
    erc20.mutate(fromBlock, {
      onSuccess: (data) => {
        addOperation(`Reindex ERC20 from block ${fromBlock}`, 'OK', data.detail)
        setErc20Feedback({ type: 'success', message: data.detail })
        setTimeout(() => setErc20Feedback(null), 8000)
      },
      onError: (err) => {
        addOperation(`Reindex ERC20 from block ${fromBlock}`, 'Error', err.message)
        setErc20Feedback({ type: 'error', message: err.message })
        setTimeout(() => setErc20Feedback(null), 8000)
      },
    })
  }

  const isSafeEventsHighlight = highlightType?.toLowerCase().includes('safe')
  const isErc20Highlight = highlightType?.toLowerCase().includes('erc20') || highlightType?.toLowerCase().includes('erc-20')

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Reindex</h2>
      <div className="space-y-3">
        <ReindexRow
          label="SafeEvents"
          onSubmit={handleSafeEvents}
          isPending={safeEvents.isPending}
          feedback={seFeedback}
          highlight={isSafeEventsHighlight}
          initialBlock={isSafeEventsHighlight ? initialBlock : undefined}
        />
        <ReindexRow
          label="ERC20"
          onSubmit={handleErc20}
          isPending={erc20.isPending}
          feedback={erc20Feedback}
          highlight={isErc20Highlight}
          initialBlock={isErc20Highlight ? initialBlock : undefined}
        />
      </div>
    </div>
  )
}
