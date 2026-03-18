import { useState, useCallback, useEffect } from 'react'
import { useSearchParams } from 'react-router-dom'
import { Search, AlertTriangle } from 'lucide-react'
import { useSafeLookup } from '../api/safeLookup'
import Address from '../components/shared/Address'
import AddressInput, { ETH_ADDRESS_REGEX } from '../components/shared/AddressInput'
import KeyValue from '../components/shared/KeyValue'
import StatCard from '../components/shared/StatCard'
import { formatNumber, formatDate } from '../lib/utils'

export default function SafeLookup() {
  const [searchParams] = useSearchParams()
  const addressParam = searchParams.get('address')
  const [input, setInput] = useState(addressParam ?? '')
  const [searchAddress, setSearchAddress] = useState<string | null>(
    addressParam && ETH_ADDRESS_REGEX.test(addressParam) ? addressParam : null,
  )

  useEffect(() => {
    if (addressParam && ETH_ADDRESS_REGEX.test(addressParam)) {
      setInput(addressParam)
      setSearchAddress(addressParam)
    }
  }, [addressParam])

  const isValidAddress = ETH_ADDRESS_REGEX.test(input)

  const { data, isLoading, error } = useSafeLookup(searchAddress)

  const handleSearch = useCallback(() => {
    if (isValidAddress) {
      setSearchAddress(input.trim())
    }
  }, [input, isValidAddress])

  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">Safe Lookup</h1>

      {/* Search box */}
      <div className="flex items-start gap-3 mb-6">
        <div className="flex-1 max-w-xl">
          <AddressInput
            value={input}
            onChange={setInput}
            placeholder="Paste Safe address (0x...)"
          />
        </div>
        <button
          type="button"
          onClick={handleSearch}
          disabled={!isValidAddress || isLoading}
          className="bg-primary/10 text-primary border border-primary/20 rounded-lg px-4 py-2.5 text-sm font-medium transition-colors hover:bg-primary/20 disabled:opacity-50 disabled:cursor-not-allowed flex items-center gap-2 mt-0"
        >
          <Search className="w-4 h-4" />
          Search
        </button>
      </div>

      {/* Error state */}
      {error && (
        <div className="bg-danger/10 border border-danger/20 rounded-lg px-4 py-3 flex items-start gap-3">
          <AlertTriangle className="w-5 h-5 text-danger mt-0.5 shrink-0" />
          <div>
            <p className="text-sm font-medium text-danger">Safe not found</p>
            <p className="text-xs text-text-secondary mt-1">
              No Safe contract found at address {searchAddress}. Verify the address and try again.
            </p>
          </div>
        </div>
      )}

      {/* Results */}
      {data && (
        <div className="space-y-6">
          {/* Header */}
          <div className="bg-surface border border-primary/10 rounded-lg p-4">
            <p className="text-xs text-text-secondary uppercase mb-1">Safe Address</p>
            <div className="flex items-center gap-2">
              <Address value={data.safe} className="text-base" />
            </div>
          </div>

          {/* Status section */}
          {data.status && (
            <div>
              <h2 className="text-sm font-bold text-text mb-3">Current Status</h2>
              <div className="grid grid-cols-2 gap-y-2 gap-x-6 mb-4">
                <KeyValue label="Nonce" value={formatNumber(data.status.nonce)} mono />
                <KeyValue label="Threshold" value={`${data.status.threshold} of ${data.status.owners.length}`} />
                <KeyValue label="Owners" value={String(data.status.owners.length)} />
                <KeyValue label="Modules" value={String(data.status.modules.length)} />
              </div>

              {/* Master copy */}
              <div className="bg-surface border border-primary/10 rounded-lg p-3 mb-4">
                <p className="text-xs text-text-secondary uppercase mb-1">Master Copy (Singleton)</p>
                <Address value={data.status.masterCopy} />
              </div>

              {/* Owners list */}
              <div className="bg-surface border border-primary/10 rounded-lg p-3 mb-4">
                <p className="text-xs text-text-secondary uppercase mb-2">Owners</p>
                <ul className="space-y-1.5">
                  {data.status.owners.map((owner) => (
                    <li key={owner} className="flex items-center gap-2">
                      <span className="w-1.5 h-1.5 rounded-full bg-primary/40 shrink-0" />
                      <Address value={owner} />
                    </li>
                  ))}
                </ul>
              </div>

              {/* Modules */}
              {data.status.modules.length > 0 && (
                <div className="bg-surface border border-primary/10 rounded-lg p-3 mb-4">
                  <p className="text-xs text-text-secondary uppercase mb-2">Enabled Modules</p>
                  <ul className="space-y-1.5">
                    {data.status.modules.map((mod_addr) => (
                      <li key={mod_addr} className="flex items-center gap-2">
                        <span className="w-1.5 h-1.5 rounded-full bg-primary/40 shrink-0" />
                        <Address value={mod_addr} />
                      </li>
                    ))}
                  </ul>
                </div>
              )}

              {/* Guard & Fallback */}
              <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
                <div className="bg-surface border border-primary/10 rounded-lg p-3">
                  <p className="text-xs text-text-secondary uppercase mb-1">Guard</p>
                  {data.status.guard ? (
                    <Address value={data.status.guard} />
                  ) : (
                    <span className="text-sm text-text-secondary">None</span>
                  )}
                </div>
                <div className="bg-surface border border-primary/10 rounded-lg p-3">
                  <p className="text-xs text-text-secondary uppercase mb-1">Fallback Handler</p>
                  {data.status.fallbackHandler ? (
                    <Address value={data.status.fallbackHandler} />
                  ) : (
                    <span className="text-sm text-text-secondary">None</span>
                  )}
                </div>
              </div>
            </div>
          )}

          {/* Creation section */}
          {data.creation && (
            <div>
              <h2 className="text-sm font-bold text-text mb-3">Creation</h2>
              <div className="bg-surface border border-primary/10 rounded-lg overflow-hidden">
                <table className="w-full">
                  <tbody>
                    <InfoRow label="Created" value={formatDate(data.creation.created)} />
                    <InfoRow
                      label="Transaction"
                      value={
                        data.creation.transactionHash ? (
                          <Address value={data.creation.transactionHash} />
                        ) : (
                          '-'
                        )
                      }
                    />
                    <InfoRow
                      label="Factory"
                      value={
                        data.creation.factoryAddress ? (
                          <Address value={data.creation.factoryAddress} />
                        ) : (
                          '-'
                        )
                      }
                    />
                    <InfoRow
                      label="Master Copy"
                      value={
                        data.creation.masterCopy ? (
                          <Address value={data.creation.masterCopy} />
                        ) : (
                          '-'
                        )
                      }
                    />
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {/* Activity section */}
          <div>
            <h2 className="text-sm font-bold text-text mb-3">Activity</h2>
            <div className="grid grid-cols-2 md:grid-cols-3 gap-3">
              <StatCard label="Multisig Transactions" value={formatNumber(data.activity.multisigTransactionCount)} />
              <StatCard label="ERC20 Transfers" value={formatNumber(data.activity.erc20TransferCount)} />
              <StatCard
                label="Last Activity"
                value={data.activity.lastActivity ? formatDate(data.activity.lastActivity) : 'Never'}
              />
            </div>
          </div>
        </div>
      )}

      {/* Empty state */}
      {!searchAddress && !data && !error && (
        <div className="flex flex-col items-center justify-center py-16 text-center">
          <Search className="w-10 h-10 text-text-secondary/30 mb-4" />
          <p className="text-sm text-text-secondary">
            Enter a Safe address above to view its status, creation info, and activity.
          </p>
        </div>
      )}
    </div>
  )
}

function InfoRow({ label, value }: { label: string; value: React.ReactNode }) {
  return (
    <tr>
      <td className="px-4 py-2.5 text-xs uppercase text-text-secondary font-medium border-t border-primary/10 w-36">
        {label}
      </td>
      <td className="px-4 py-2.5 text-sm text-text border-t border-primary/10">{value}</td>
    </tr>
  )
}
