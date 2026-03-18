import { useState } from 'react'
import { Check, X, Loader2, Eye, EyeOff } from 'lucide-react'
import { useServiceInfo, useSingletons, useDeployments, testConnection } from '../api/diagnostics'
import { getApiBaseUrl, getChainId } from '../api/client'
import Address from '../components/shared/Address'
import ErrorState from '../components/shared/ErrorState'
import { formatNumber } from '../lib/utils'

export default function SystemInfo() {
  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">System Info</h1>
      <div className="space-y-8">
        <ApiConnectionSection />
        <div className="border-t border-primary/10" />
        <ServiceSection />
        <div className="border-t border-primary/10" />
        <MasterCopiesSection />
        <div className="border-t border-primary/10" />
        <DeploymentsSection />
      </div>
    </div>
  )
}

function ApiConnectionSection() {
  const [showKey, setShowKey] = useState(false)
  const [testResult, setTestResult] = useState<'idle' | 'loading' | 'success' | 'error'>('idle')
  const [testError, setTestError] = useState<string | null>(null)

  const apiUrl = getApiBaseUrl() || '(not configured)'
  const chainId = getChainId()
  const key = localStorage.getItem(`admin_api_key_${chainId}`) ?? ''
  const maskedKey = key ? key.slice(0, 4) + '...' + key.slice(-4) : '(not set)'

  async function handleTest() {
    setTestResult('loading')
    setTestError(null)
    try {
      await testConnection()
      setTestResult('success')
    } catch (e) {
      setTestResult('error')
      setTestError(e instanceof Error ? e.message : 'Connection failed')
    }
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">API Connection</h2>
      <div className="space-y-3">
        <div className="flex items-center gap-3">
          <label className="text-xs font-medium uppercase text-text-secondary w-12 shrink-0">URL</label>
          <span className="text-sm font-mono text-text-secondary bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 flex-1">
            {apiUrl}
          </span>
        </div>
        <div className="flex items-center gap-3">
          <label className="text-xs font-medium uppercase text-text-secondary w-12 shrink-0">Key</label>
          <span className="text-sm font-mono text-text-secondary bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 flex-1">
            {showKey ? key : maskedKey}
          </span>
          <button
            type="button"
            onClick={() => setShowKey(!showKey)}
            className="p-2 text-text-secondary hover:text-text transition-colors"
            title={showKey ? 'Hide' : 'Show'}
          >
            {showKey ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
          </button>
          <button
            type="button"
            onClick={handleTest}
            disabled={testResult === 'loading'}
            className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text disabled:opacity-50 flex items-center gap-2"
          >
            {testResult === 'loading' ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : testResult === 'success' ? (
              <Check className="w-3.5 h-3.5 text-success" />
            ) : testResult === 'error' ? (
              <X className="w-3.5 h-3.5 text-danger" />
            ) : null}
            Test
          </button>
        </div>
        {testResult === 'error' && testError && (
          <p className="text-xs text-danger ml-15">{testError}</p>
        )}
      </div>
    </div>
  )
}

function ServiceSection() {
  const { data, isLoading, error, refetch } = useServiceInfo()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading || !data) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Service</h2>
        <div className="space-y-2">
          {Array.from({ length: 4 }).map((_, i) => (
            <div key={i} className="h-5 w-64 bg-surface-alt rounded animate-pulse" />
          ))}
        </div>
      </div>
    )
  }

  const fields = [
    { label: 'Name', value: data.name },
    { label: 'Version', value: data.version },
    { label: 'L2 Network', value: data.settings?.ETH_L2_NETWORK ? 'Yes' : 'No' },
    { label: 'Reorg Blocks', value: String(data.settings?.ETH_REORG_BLOCKS ?? '-') },
  ]

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Service</h2>
      <div className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2">
        {fields.map((f) => (
          <div key={f.label} className="contents">
            <span className="text-xs font-medium uppercase text-text-secondary">{f.label}</span>
            <span className="text-sm text-text">{f.value}</span>
          </div>
        ))}
      </div>
    </div>
  )
}

function MasterCopiesSection() {
  const { data, isLoading, error, refetch } = useSingletons()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Master Copies</h2>
        <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Version</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">L2</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Block</th>
              </tr>
            </thead>
            <tbody>
              {Array.from({ length: 3 }).map((_, i) => (
                <tr key={i}>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-32 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-20 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-8 bg-surface-alt rounded animate-pulse mx-auto" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-24 bg-surface-alt rounded animate-pulse ml-auto" /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Master Copies</h2>
      {!data?.length ? (
        <p className="text-sm text-text-secondary">No master copies found.</p>
      ) : (
        <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
          <table className="w-full">
            <thead>
              <tr className="bg-surface-alt">
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Version</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">L2</th>
                <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Last Indexed Block</th>
              </tr>
            </thead>
            <tbody>
              {data.map((singleton) => (
                <tr key={singleton.address} className="hover:bg-primary/5 transition-colors">
                  <td className="px-4 py-3 text-sm border-t border-primary/10">
                    <Address value={singleton.address} />
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-text">
                    {singleton.version || '-'}
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-center">
                    {singleton.l2 ? (
                      <span className="inline-block w-2 h-2 rounded-full bg-primary" />
                    ) : (
                      <span className="text-text-secondary">-</span>
                    )}
                  </td>
                  <td className="px-4 py-3 text-sm border-t border-primary/10 text-right font-mono text-text-secondary">
                    {formatNumber(singleton.lastIndexedBlockNumber)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  )
}

function DeploymentsSection() {
  const { data, isLoading, error, refetch } = useDeployments()

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  if (isLoading) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Deployments</h2>
        <div className="space-y-2">
          {Array.from({ length: 3 }).map((_, i) => (
            <div key={i} className="h-5 w-48 bg-surface-alt rounded animate-pulse" />
          ))}
        </div>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Deployments</h2>
      {!data?.length ? (
        <p className="text-sm text-text-secondary">No deployments found.</p>
      ) : (
        <div className="space-y-3">
          {data.map((deployment) => (
            <div key={deployment.version} className="bg-surface border border-primary/10 rounded-lg p-3">
              <span className="text-sm font-medium text-text">{deployment.version}</span>
              <span className="text-xs text-text-secondary ml-2">
                {deployment.contracts.map((c) => c.contractName).join(', ')}
              </span>
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
