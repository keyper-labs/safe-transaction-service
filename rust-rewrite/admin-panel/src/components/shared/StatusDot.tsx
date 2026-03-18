interface StatusDotProps {
  color: 'green' | 'yellow' | 'red' | 'gray'
  className?: string
}

const colorMap = {
  green: 'bg-success',
  yellow: 'bg-warning',
  red: 'bg-danger',
  gray: 'bg-text-secondary',
}

export default function StatusDot({ color, className = '' }: StatusDotProps) {
  return (
    <span
      className={`inline-block w-2 h-2 rounded-full ${colorMap[color]} ${className}`}
    />
  )
}
