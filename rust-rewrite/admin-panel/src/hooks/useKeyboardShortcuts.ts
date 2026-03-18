import { useEffect } from 'react'

interface ShortcutHandlers {
  onCommandPalette?: () => void
  onEscape?: () => void
  onSubmit?: () => void
}

export function useKeyboardShortcuts({ onCommandPalette, onEscape, onSubmit }: ShortcutHandlers) {
  useEffect(() => {
    function handleKeyDown(e: KeyboardEvent) {
      // Cmd+K or Ctrl+K -> command palette
      if ((e.metaKey || e.ctrlKey) && e.key === 'k') {
        e.preventDefault()
        onCommandPalette?.()
        return
      }

      // Escape -> close
      if (e.key === 'Escape') {
        onEscape?.()
        return
      }

      // Ctrl+Enter -> submit
      if (e.ctrlKey && e.key === 'Enter') {
        e.preventDefault()
        onSubmit?.()
        return
      }
    }

    document.addEventListener('keydown', handleKeyDown)
    return () => document.removeEventListener('keydown', handleKeyDown)
  }, [onCommandPalette, onEscape, onSubmit])
}
