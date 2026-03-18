interface Tab {
  id: string
  label: string
  badge?: number | 'warning'
}

interface TabsProps {
  tabs: Tab[]
  activeTab: string
  onChange: (id: string) => void
}

export default function Tabs({ tabs, activeTab, onChange }: TabsProps) {
  return (
    <div className="flex gap-1 border-b border-primary/10 mb-6">
      {tabs.map((tab) => (
        <button
          key={tab.id}
          type="button"
          onClick={() => onChange(tab.id)}
          className={`px-4 py-2 text-sm font-medium transition-colors relative ${
            activeTab === tab.id
              ? 'text-primary'
              : 'text-text-secondary hover:text-text'
          }`}
        >
          {tab.label}
          {tab.badge !== undefined && (
            <span className={`ml-1.5 text-xs px-1.5 py-0.5 rounded-full ${
              tab.badge === 'warning'
                ? 'bg-warning/20 text-warning'
                : typeof tab.badge === 'number' && tab.badge > 0
                  ? 'bg-danger/20 text-danger'
                  : 'bg-primary/10 text-primary'
            }`}>
              {tab.badge === 'warning' ? '!' : tab.badge}
            </span>
          )}
          {activeTab === tab.id && (
            <div className="absolute bottom-0 left-0 right-0 h-0.5 bg-primary" />
          )}
        </button>
      ))}
    </div>
  )
}
