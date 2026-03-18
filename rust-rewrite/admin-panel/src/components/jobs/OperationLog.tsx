import { useState, useCallback, useEffect } from 'react'

const STORAGE_KEY = 'admin_operation_log'
const MAX_ENTRIES = 20

export interface OperationEntry {
  timestamp: string
  description: string
  result: 'OK' | 'Error'
  detail?: string
}

function loadEntries(): OperationEntry[] {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return []
    return JSON.parse(raw) as OperationEntry[]
  } catch {
    return []
  }
}

function saveEntries(entries: OperationEntry[]) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(entries.slice(0, MAX_ENTRIES)))
}

/**
 * Add an operation entry. Call from outside React (mutation callbacks).
 * Dispatches a storage event so the OperationLog component re-renders.
 */
export function addOperation(description: string, result: 'OK' | 'Error', detail?: string) {
  const entries = loadEntries()
  const entry: OperationEntry = {
    timestamp: new Date().toLocaleTimeString('en-US', { hour: '2-digit', minute: '2-digit', hour12: false }),
    description,
    result,
    detail,
  }
  const updated = [entry, ...entries].slice(0, MAX_ENTRIES)
  saveEntries(updated)
  // Signal the component to re-render
  window.dispatchEvent(new Event('operation-log-updated'))
}

export default function OperationLog() {
  const [entries, setEntries] = useState<OperationEntry[]>(loadEntries)

  const refresh = useCallback(() => {
    setEntries(loadEntries())
  }, [])

  useEffect(() => {
    window.addEventListener('operation-log-updated', refresh)
    return () => window.removeEventListener('operation-log-updated', refresh)
  }, [refresh])

  if (entries.length === 0) {
    return (
      <div>
        <h2 className="text-sm font-bold text-text mb-3">Recent Operations</h2>
        <p className="text-xs text-text-secondary">No operations recorded yet.</p>
      </div>
    )
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Recent Operations</h2>
      <div className="space-y-1.5">
        {entries.map((entry, i) => (
          <div key={`${entry.timestamp}-${i}`} className="flex items-start gap-3 text-sm">
            <span className="font-mono text-text-secondary text-xs shrink-0 pt-0.5">{entry.timestamp}</span>
            <span className="text-text">{entry.description}</span>
            <span className="text-xs shrink-0 ml-auto">
              {entry.result === 'OK' ? (
                <span className="text-success">OK</span>
              ) : (
                <span className="text-danger">Error</span>
              )}
            </span>
          </div>
        ))}
      </div>
    </div>
  )
}
