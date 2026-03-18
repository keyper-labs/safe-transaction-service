interface KeyValueProps {
  label: string
  value: string | React.ReactNode
  mono?: boolean
}

export default function KeyValue({ label, value, mono }: KeyValueProps) {
  return (
    <div className="flex items-baseline gap-3">
      <span className="text-xs font-medium uppercase text-text-secondary shrink-0">{label}</span>
      <span className={`text-sm text-text ${mono ? 'font-mono' : ''}`}>{value}</span>
    </div>
  )
}
