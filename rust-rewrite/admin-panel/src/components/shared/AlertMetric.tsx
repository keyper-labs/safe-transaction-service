interface AlertMetricProps {
  label: string
  value: string
  severity: 'red' | 'yellow' | 'neutral'
  mono?: boolean
}

const severityStyles = {
  red: 'bg-danger/10 border-danger/20 text-danger',
  yellow: 'bg-warning/10 border-warning/20 text-warning',
  neutral: 'bg-surface border-primary/10 text-text',
}

export default function AlertMetric({ label, value, severity, mono }: AlertMetricProps) {
  return (
    <div className={`rounded-lg border px-4 py-3 ${severityStyles[severity]}`}>
      <p className="text-xs uppercase opacity-70">{label}</p>
      <p className={`text-lg font-bold mt-0.5 ${mono ? 'font-mono' : ''}`}>{value}</p>
    </div>
  )
}
