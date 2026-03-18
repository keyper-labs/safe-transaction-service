export default function StatCard({ label, value, color }: { label: string; value: string; color?: string }) {
  return (
    <div className="bg-surface border border-primary/10 rounded-lg p-3">
      <p className="text-xs text-text-secondary uppercase">{label}</p>
      <p className={`text-lg font-bold font-mono mt-1 ${color ?? 'text-text'}`}>{value}</p>
    </div>
  )
}
