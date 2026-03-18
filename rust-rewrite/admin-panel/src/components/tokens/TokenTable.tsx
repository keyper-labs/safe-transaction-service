import { useState, useEffect, useRef } from 'react'
import { Coins } from 'lucide-react'
import Address from '../shared/Address'
import EmptyState from '../shared/EmptyState'
import ErrorState from '../shared/ErrorState'
import Highlight from '../shared/Highlight'
import TokenFlagToggle from './TokenFlagToggle'
import TokenBulkActions from './TokenBulkActions'
import { useTokens } from '../../api/tokens'
import type { Token } from '../../api/tokens'

const PAGE_SIZE = 20

export default function TokenTable() {
  const [search, setSearch] = useState('')
  const [debouncedSearch, setDebouncedSearch] = useState('')
  const [trustedFilter, setTrustedFilter] = useState<boolean | undefined>(undefined)
  const [spamFilter, setSpamFilter] = useState<boolean | undefined>(undefined)
  const [page, setPage] = useState(0)
  const [selected, setSelected] = useState<Set<string>>(new Set())
  const debounceRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined)

  useEffect(() => {
    if (debounceRef.current) clearTimeout(debounceRef.current)
    debounceRef.current = setTimeout(() => {
      setDebouncedSearch(search)
      setPage(0)
    }, 300)
    return () => {
      if (debounceRef.current) clearTimeout(debounceRef.current)
    }
  }, [search])

  const { data, isLoading, error, refetch } = useTokens({
    search: debouncedSearch || undefined,
    trusted: trustedFilter,
    spam: spamFilter,
    limit: PAGE_SIZE,
    offset: page * PAGE_SIZE,
  })

  const tokens = data?.results ?? []
  const totalCount = data?.count ?? 0
  const totalPages = Math.ceil(totalCount / PAGE_SIZE)

  function toggleSelect(address: string) {
    setSelected((prev) => {
      const next = new Set(prev)
      if (next.has(address)) next.delete(address)
      else next.add(address)
      return next
    })
  }

  function toggleSelectAll() {
    if (tokens.every((t: Token) => selected.has(t.address))) {
      setSelected((prev) => {
        const next = new Set(prev)
        tokens.forEach((t: Token) => next.delete(t.address))
        return next
      })
    } else {
      setSelected((prev) => {
        const next = new Set(prev)
        tokens.forEach((t: Token) => next.add(t.address))
        return next
      })
    }
  }

  function clearFilters() {
    setSearch('')
    setDebouncedSearch('')
    setTrustedFilter(undefined)
    setSpamFilter(undefined)
    setPage(0)
  }

  if (error) {
    return <ErrorState error={error} onRetry={() => refetch()} />
  }

  return (
    <div>
      <div className="flex items-center gap-3 mb-4">
        <input
          type="text"
          placeholder="Search name/symbol..."
          value={search}
          onChange={(e) => setSearch(e.target.value)}
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30 w-64"
        />
        <select
          value={trustedFilter === undefined ? '' : String(trustedFilter)}
          onChange={(e) => {
            const v = e.target.value
            setTrustedFilter(v === '' ? undefined : v === 'true')
            setPage(0)
          }}
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
        >
          <option value="">Trusted: All</option>
          <option value="true">Trusted: Yes</option>
          <option value="false">Trusted: No</option>
        </select>
        <select
          value={spamFilter === undefined ? '' : String(spamFilter)}
          onChange={(e) => {
            const v = e.target.value
            setSpamFilter(v === '' ? undefined : v === 'true')
            setPage(0)
          }}
          className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
        >
          <option value="">Spam: All</option>
          <option value="true">Spam: Yes</option>
          <option value="false">Spam: No</option>
        </select>
      </div>

      <TokenBulkActions
        selectedAddresses={Array.from(selected)}
        onComplete={() => setSelected(new Set())}
      />

      {isLoading ? (
        <TableSkeleton />
      ) : tokens.length === 0 ? (
        <EmptyState
          icon={<Coins className="w-8 h-8" />}
          title="No tokens found matching your filters."
          action={{ label: 'Clear filters', onClick: clearFilters }}
        />
      ) : (
        <>
          <div className="bg-surface rounded-lg border border-primary/10 overflow-auto max-h-[70vh] mt-3">
            <table className="w-full">
              <thead>
                <tr className="bg-surface-alt sticky top-0 z-10">
                  <th className="px-4 py-2 text-left w-10">
                    <input
                      type="checkbox"
                      checked={tokens.length > 0 && tokens.every((t: Token) => selected.has(t.address))}
                      onChange={toggleSelectAll}
                      className="rounded border-primary/20 bg-surface-alt"
                    />
                  </th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Address</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Name</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Symbol</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Dec</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Trust</th>
                  <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-center">Spam</th>
                </tr>
              </thead>
              <tbody>
                {tokens.map((token: Token) => (
                  <tr key={token.address} className="group hover:bg-primary/5 transition-colors">
                    <td className="px-4 py-3 border-t border-primary/10">
                      <input
                        type="checkbox"
                        checked={selected.has(token.address)}
                        onChange={() => toggleSelect(token.address)}
                        className="rounded border-primary/20 bg-surface-alt"
                      />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10">
                      <Address value={token.address} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-text">
                      <Highlight text={token.name} query={debouncedSearch} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-text-secondary">
                      <Highlight text={token.symbol} query={debouncedSearch} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-text-secondary text-right font-mono">
                      {token.decimals}
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-center">
                      <TokenFlagToggle address={token.address} field="trusted" value={token.trusted} />
                    </td>
                    <td className="px-4 py-3 text-sm border-t border-primary/10 text-center">
                      <TokenFlagToggle address={token.address} field="spam" value={token.spam} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>

          <div className="flex items-center justify-between mt-3">
            <span className="text-xs text-text-secondary">
              {totalCount} token{totalCount !== 1 ? 's' : ''} / {PAGE_SIZE} per page
            </span>
            <div className="flex items-center gap-1">
              <button
                type="button"
                disabled={page === 0}
                onClick={() => setPage((p) => Math.max(0, p - 1))}
                className="px-3 py-1 text-sm text-text-secondary hover:text-text disabled:opacity-30 transition-colors"
              >
                &lt;
              </button>
              {Array.from({ length: Math.min(totalPages, 7) }).map((_, i) => {
                let pageNum: number
                if (totalPages <= 7) {
                  pageNum = i
                } else if (page < 3) {
                  pageNum = i
                } else if (page > totalPages - 4) {
                  pageNum = totalPages - 7 + i
                } else {
                  pageNum = page - 3 + i
                }
                return (
                  <button
                    key={pageNum}
                    type="button"
                    onClick={() => setPage(pageNum)}
                    className={`px-2.5 py-1 text-sm rounded transition-colors ${
                      page === pageNum
                        ? 'bg-primary/10 text-primary font-medium'
                        : 'text-text-secondary hover:text-text'
                    }`}
                  >
                    {pageNum + 1}
                  </button>
                )
              })}
              <button
                type="button"
                disabled={page >= totalPages - 1}
                onClick={() => setPage((p) => Math.min(totalPages - 1, p + 1))}
                className="px-3 py-1 text-sm text-text-secondary hover:text-text disabled:opacity-30 transition-colors"
              >
                &gt;
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  )
}

function TableSkeleton() {
  return (
    <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden mt-3">
      <table className="w-full">
        <thead>
          <tr className="bg-surface-alt">
            <th className="px-4 py-2 w-10"><div className="h-4 w-4 bg-surface rounded" /></th>
            <th className="px-4 py-2 text-left"><div className="h-3 w-16 bg-surface rounded" /></th>
            <th className="px-4 py-2 text-left"><div className="h-3 w-12 bg-surface rounded" /></th>
            <th className="px-4 py-2 text-left"><div className="h-3 w-14 bg-surface rounded" /></th>
            <th className="px-4 py-2 text-right"><div className="h-3 w-8 bg-surface rounded ml-auto" /></th>
            <th className="px-4 py-2 text-center"><div className="h-3 w-10 bg-surface rounded mx-auto" /></th>
            <th className="px-4 py-2 text-center"><div className="h-3 w-10 bg-surface rounded mx-auto" /></th>
          </tr>
        </thead>
        <tbody>
          {Array.from({ length: 10 }).map((_, i) => (
            <tr key={i}>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-4 bg-surface-alt rounded animate-pulse" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-32 bg-surface-alt rounded animate-pulse" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-24 bg-surface-alt rounded animate-pulse" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-16 bg-surface-alt rounded animate-pulse" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-8 bg-surface-alt rounded animate-pulse ml-auto" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-4 bg-surface-alt rounded-full animate-pulse mx-auto" /></td>
              <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-4 bg-surface-alt rounded-full animate-pulse mx-auto" /></td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
