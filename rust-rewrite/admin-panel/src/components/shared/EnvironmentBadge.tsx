function getEnvironment(): { label: string; className: string } | null {
  const hostname = window.location.hostname
  if (hostname === 'localhost' || hostname === '127.0.0.1') {
    return { label: 'DEV', className: 'bg-blue-500/20 text-blue-400' }
  }
  if (hostname.includes('staging') || hostname.includes('test')) {
    return { label: 'STAGING', className: 'bg-warning/20 text-warning' }
  }
  return null // production — no badge
}

export default function EnvironmentBadge() {
  const env = getEnvironment()
  if (!env) return null
  return (
    <span className={`text-xs font-medium px-2 py-0.5 rounded ${env.className}`}>
      {env.label}
    </span>
  )
}
