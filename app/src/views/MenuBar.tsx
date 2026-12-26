import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { MENUS, type Dialog } from '../lib/about'

/** The menu bar above the steps. Arrow keys, Enter and Escape work as in a desktop menu. */
export default function MenuBar(props: { onOpen: (d: Dialog) => void }) {
  const [open, setOpen] = useState<number | null>(null)
  const bar = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (open === null) return
    const away = (e: MouseEvent) => !bar.current?.contains(e.target as Node) && setOpen(null)
    window.addEventListener('mousedown', away)
    return () => window.removeEventListener('mousedown', away)
  }, [open])

  const title = (i: number) => bar.current?.querySelectorAll<HTMLElement>('.menu-title')[i]
  const items = () => [...(bar.current?.querySelectorAll<HTMLElement>('.menu-items [role=menuitem]') ?? [])]

  const onKey = (e: ReactKeyboardEvent) => {
    const titles = MENUS.map((_, i) => title(i))
    const at = open ?? titles.indexOf(document.activeElement as HTMLElement)
    if (e.key === 'Escape' && open !== null) {
      setOpen(null)
      title(open)?.focus()
    } else if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
      const to = (at + (e.key === 'ArrowRight' ? 1 : -1) + MENUS.length) % MENUS.length
      if (open !== null) setOpen(to)
      title(to)?.focus()
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (open === null) {
        setOpen(at)
        // The items exist after the next render.
        requestAnimationFrame(() => items()[0]?.focus())
      } else {
        const list = items()
        const cur = list.indexOf(document.activeElement as HTMLElement)
        const next = e.key === 'ArrowDown' ? cur + 1 : cur < 0 ? list.length - 1 : cur - 1
        list[(next + list.length) % list.length]?.focus()
      }
    } else return
    e.preventDefault()
  }

  return (
    <div className="menubar" role="menubar" aria-label="Main menu" ref={bar} onKeyDown={onKey}>
      {MENUS.map((m, i) => (
        <div className="menu-slot" key={m.label}>
          <button
            role="menuitem"
            aria-haspopup="menu"
            aria-expanded={open === i}
            className={`menu-title ${open === i ? 'open' : ''}`}
            onClick={() => setOpen(open === i ? null : i)}
            onMouseEnter={() => open !== null && setOpen(i)}
          >
            {m.label}
          </button>
          {open === i && (
            <div className="menu-items" role="menu" aria-label={m.label}>
              {m.items.map((it) => (
                <button
                  key={it.dialog}
                  role="menuitem"
                  onClick={() => {
                    setOpen(null)
                    title(i)?.focus()
                    props.onOpen(it.dialog)
                  }}
                >
                  <span>{it.label}</span>
                  {it.shortcut && <span className="muted small">{it.shortcut}</span>}
                </button>
              ))}
            </div>
          )}
        </div>
      ))}
    </div>
  )
}
