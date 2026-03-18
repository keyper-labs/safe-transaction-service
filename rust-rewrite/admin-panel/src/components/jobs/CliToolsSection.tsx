import { useState } from 'react'
import { CheckCircle, XCircle, Loader2, Terminal, Shield, Database, Wrench } from 'lucide-react'
import { useBackfillEthereumTx, useCheckChainId, useCheckIndexProblems, useSetupStatus } from '../../api/jobs'
import { addOperation } from './OperationLog'
import { formatNumber } from '../../lib/utils'

type FeedbackState = null | { type: 'success'; message: string } | { type: 'error'; message: string }

function FeedbackLine({ feedback }: { feedback: FeedbackState }) {
  if (!feedback) return null
  return (
    <div className={`flex items-center gap-2 text-xs mt-2 ${
      feedback.type === 'success' ? 'text-success' : 'text-danger'
    }`}>
      {feedback.type === 'success'
        ? <CheckCircle className="w-3.5 h-3.5 shrink-0" />
        : <XCircle className="w-3.5 h-3.5 shrink-0" />
      }
      <span>{feedback.message}</span>
    </div>
  )
}

export default function CliToolsSection() {
  const setupStatus = useSetupStatus()
  const checkChainId = useCheckChainId()
  const checkIndex = useCheckIndexProblems()
  const backfill = useBackfillEthereumTx()

  const [chainIdFeedback, setChainIdFeedback] = useState<FeedbackState>(null)
  const [indexFeedback, setIndexFeedback] = useState<FeedbackState>(null)
  const [backfillFeedback, setBackfillFeedback] = useState<FeedbackState>(null)

  function handleCheckChainId() {
    setChainIdFeedback(null)
    checkChainId.mutate(undefined, {
      onSuccess: (data) => {
        addOperation('Check Chain ID', data.matches ? 'OK' : 'Error', data.detail)
        setChainIdFeedback({
          type: data.matches ? 'success' : 'error',
          message: data.detail,
        })
      },
      onError: (err) => {
        addOperation('Check Chain ID', 'Error', err.message)
        setChainIdFeedback({ type: 'error', message: err.message })
      },
    })
  }

  function handleCheckIndex() {
    setIndexFeedback(null)
    checkIndex.mutate(undefined, {
      onSuccess: (data) => {
        addOperation('Check Index Problems', 'OK', data.detail)
        setIndexFeedback({ type: 'success', message: data.detail })
      },
      onError: (err) => {
        addOperation('Check Index Problems', 'Error', err.message)
        setIndexFeedback({ type: 'error', message: err.message })
      },
    })
  }

  function handleBackfill() {
    setBackfillFeedback(null)
    backfill.mutate(undefined, {
      onSuccess: (data) => {
        addOperation('Backfill EthereumTx', 'OK', data.detail)
        setBackfillFeedback({ type: 'success', message: data.detail })
      },
      onError: (err) => {
        addOperation('Backfill EthereumTx', 'Error', err.message)
        setBackfillFeedback({ type: 'error', message: err.message })
      },
    })
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3 flex items-center gap-2">
        <Terminal className="w-4 h-4" />
        Diagnostics & Tools
      </h2>

      <div className="space-y-4">
        {/* Setup Status (read-only) */}
        <div className="bg-surface border border-primary/10 rounded-lg p-4">
          <div className="flex items-center gap-2 mb-2">
            <Wrench className="w-4 h-4 text-text-secondary" />
            <span className="text-sm font-medium text-text">Service Setup</span>
          </div>
          {setupStatus.isLoading ? (
            <div className="h-4 w-48 bg-surface-alt rounded animate-pulse" />
          ) : setupStatus.data ? (
            <p className="text-xs text-text-secondary">
              {formatNumber(setupStatus.data.masterCopies)} master copies · {formatNumber(setupStatus.data.proxyFactories)} proxy factories · {formatNumber(setupStatus.data.indexingCursors)} indexing cursors
            </p>
          ) : (
            <p className="text-xs text-text-secondary">Unable to load setup status</p>
          )}
        </div>

        {/* Check Chain ID */}
        <div className="bg-surface border border-primary/10 rounded-lg p-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Shield className="w-4 h-4 text-text-secondary" />
              <div>
                <span className="text-sm font-medium text-text">Check Chain ID</span>
                <p className="text-xs text-text-secondary">Validates RPC chain ID matches the database</p>
              </div>
            </div>
            <button
              type="button"
              onClick={handleCheckChainId}
              disabled={checkChainId.isPending}
              className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-3 py-1.5 text-xs transition-colors hover:text-text disabled:opacity-40 flex items-center gap-1.5"
            >
              {checkChainId.isPending && <Loader2 className="w-3 h-3 animate-spin" />}
              Run Check
            </button>
          </div>
          <FeedbackLine feedback={chainIdFeedback} />
        </div>

        {/* Check Index Problems */}
        <div className="bg-surface border border-primary/10 rounded-lg p-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Database className="w-4 h-4 text-text-secondary" />
              <div>
                <span className="text-sm font-medium text-text">Check Index Problems</span>
                <p className="text-xs text-text-secondary">Compares stored vs on-chain nonces to detect drift</p>
              </div>
            </div>
            <button
              type="button"
              onClick={handleCheckIndex}
              disabled={checkIndex.isPending}
              className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-3 py-1.5 text-xs transition-colors hover:text-text disabled:opacity-40 flex items-center gap-1.5"
            >
              {checkIndex.isPending && <Loader2 className="w-3 h-3 animate-spin" />}
              Run Check
            </button>
          </div>
          <FeedbackLine feedback={indexFeedback} />
        </div>

        {/* Backfill EthereumTx */}
        <div className="bg-surface border border-primary/10 rounded-lg p-4">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Database className="w-4 h-4 text-text-secondary" />
              <div>
                <span className="text-sm font-medium text-text">Backfill EthereumTx</span>
                <p className="text-xs text-text-secondary">Counts stub transactions needing RPC enrichment</p>
              </div>
            </div>
            <button
              type="button"
              onClick={handleBackfill}
              disabled={backfill.isPending}
              className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-3 py-1.5 text-xs transition-colors hover:text-text disabled:opacity-40 flex items-center gap-1.5"
            >
              {backfill.isPending && <Loader2 className="w-3 h-3 animate-spin" />}
              Check Stubs
            </button>
          </div>
          <FeedbackLine feedback={backfillFeedback} />
        </div>
      </div>
    </div>
  )
}
