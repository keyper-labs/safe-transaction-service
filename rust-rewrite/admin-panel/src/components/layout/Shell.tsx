import { useState } from 'react'
import { Outlet } from 'react-router-dom'
import Header from './Header'
import Sidebar from './Sidebar'
import CommandPalette from './CommandPalette'
import { useKeyboardShortcuts } from '../../hooks/useKeyboardShortcuts'

export default function Shell() {
  const [paletteOpen, setPaletteOpen] = useState(false)

  useKeyboardShortcuts({
    onCommandPalette: () => setPaletteOpen(true),
    onEscape: () => setPaletteOpen(false),
  })

  return (
    <div className="flex flex-col h-screen">
      <Header />
      <div className="flex flex-1 overflow-hidden">
        <Sidebar />
        <main className="flex-1 overflow-y-auto bg-background p-6">
          <div className="max-w-6xl">
            <Outlet />
          </div>
        </main>
      </div>
      <CommandPalette open={paletteOpen} onClose={() => setPaletteOpen(false)} />
    </div>
  )
}
