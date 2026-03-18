import { NavLink } from 'react-router-dom'
import { LayoutDashboard, FileCode, Coins, Cog, Info, Search } from 'lucide-react'
import { useRecentErrors } from '../../api/diagnostics'

const navItems = [
  { to: '/', label: 'Dashboard', icon: LayoutDashboard },
  { to: '/contracts', label: 'Contracts', icon: FileCode },
  { to: '/tokens', label: 'Tokens', icon: Coins },
  { to: '/jobs', label: 'Jobs', icon: Cog },
  { to: '/safe', label: 'Safe Lookup', icon: Search },
]

const bottomItems = [
  { to: '/system', label: 'System Info', icon: Info },
]

export default function Sidebar() {
  const { data: errData } = useRecentErrors(30_000)
  const errorCount = errData?.count ?? 0

  return (
    <aside className="w-[200px] bg-surface-alt flex flex-col shrink-0 h-full">
      <nav className="flex-1 py-4">
        <ul className="space-y-0.5">
          {navItems.map((item) => (
            <li key={item.to}>
              <NavLink
                to={item.to}
                end={item.to === '/'}
                className={({ isActive }) =>
                  `flex items-center gap-3 px-4 py-2 text-sm transition-colors ${
                    isActive
                      ? 'text-primary bg-primary/5 border-l-2 border-primary'
                      : 'text-text-secondary hover:text-white border-l-2 border-transparent'
                  }`
                }
              >
                <item.icon className="w-4 h-4" />
                {item.label}
                {item.to === '/' && errorCount > 0 && (
                  <span className="ml-auto text-xs bg-danger/20 text-danger px-1.5 py-0.5 rounded-full font-mono">
                    {errorCount > 99 ? '99+' : errorCount}
                  </span>
                )}
              </NavLink>
            </li>
          ))}
        </ul>

        <div className="border-t border-primary/10 my-4 mx-4" />

        <ul className="space-y-0.5">
          {bottomItems.map((item) => (
            <li key={item.to}>
              <NavLink
                to={item.to}
                className={({ isActive }) =>
                  `flex items-center gap-3 px-4 py-2 text-sm transition-colors ${
                    isActive
                      ? 'text-primary bg-primary/5 border-l-2 border-primary'
                      : 'text-text-secondary hover:text-white border-l-2 border-transparent'
                  }`
                }
              >
                <item.icon className="w-4 h-4" />
                {item.label}
              </NavLink>
            </li>
          ))}
        </ul>
      </nav>
    </aside>
  )
}
