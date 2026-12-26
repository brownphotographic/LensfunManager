import { useEffect, useRef, type ReactNode } from 'react'

/** A popup over the app: closes with ✕, Escape or a click outside. */
export default function Modal(props: { title: string; label?: string; className?: string; onClose: () => void; footer?: ReactNode; children: ReactNode }) {
  const { onClose } = props
  const box = useRef<HTMLDivElement>(null)
  // Focus moves into the popup and back, so the keyboard scrolls the popup.
  useEffect(() => {
    const before = document.activeElement
    box.current?.focus({ preventScroll: true })
    return () => {
      if (before instanceof HTMLElement) before.focus()
    }
  }, [])
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  }, [onClose])
  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div ref={box} tabIndex={-1} className={`modal ${props.className ?? ''}`} role="dialog" aria-modal="true" aria-label={props.label ?? props.title} onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{props.title}</h2>
          <button className="link" onClick={onClose} aria-label="Close">
            ✕
          </button>
        </div>
        {props.children}
        <div className="modal-foot">
          {props.footer ?? (
            <button className="primary" onClick={onClose}>
              Close
            </button>
          )}
        </div>
      </div>
    </div>
  )
}
