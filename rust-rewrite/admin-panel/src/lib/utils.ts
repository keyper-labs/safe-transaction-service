/**
 * Truncate an Ethereum address: 0x1234...abcd
 */
export function formatAddress(address: string, chars: number = 4): string {
  if (!address || address.length < 10) return address
  return `${address.slice(0, chars + 2)}...${address.slice(-chars)}`
}

/**
 * Format a number with commas: 1234567 -> "1,234,567"
 */
export function formatNumber(n: number | string | undefined | null): string {
  if (n === undefined || n === null) return '-'
  const num = typeof n === 'string' ? parseFloat(n) : n
  if (isNaN(num)) return '-'
  return num.toLocaleString('en-US')
}

/**
 * Format a block number: 65500000 -> "65,500,000"
 * For compact display: 65500000 -> "65.5M"
 */
export function formatBlock(block: number | undefined | null, compact: boolean = false): string {
  if (block === undefined || block === null) return '-'
  if (compact) {
    if (block >= 1_000_000) return `${(block / 1_000_000).toFixed(1)}M`
    if (block >= 1_000) return `${(block / 1_000).toFixed(1)}K`
  }
  return formatNumber(block)
}

/**
 * Copy text to clipboard
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text)
    return true
  } catch {
    return false
  }
}

/**
 * Classname helper — joins truthy strings
 */
export function cn(...classes: (string | false | null | undefined)[]): string {
  return classes.filter(Boolean).join(' ')
}

/**
 * Format bytes as human-readable: 1234567 -> "1.18 MB"
 */
export function formatBytes(bytes: number): string {
  if (bytes === 0) return '0 B'
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  const i = Math.floor(Math.log(bytes) / Math.log(1024))
  const value = bytes / Math.pow(1024, i)
  return `${value.toFixed(i === 0 ? 0 : 2)} ${units[i]}`
}

/**
 * Format a date string or timestamp for display
 */
export function formatDate(date: string | number | Date | undefined | null): string {
  if (!date) return '-'
  const d = new Date(date)
  if (isNaN(d.getTime())) return '-'
  return d.toLocaleString('en-US', {
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  })
}
