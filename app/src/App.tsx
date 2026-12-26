import { useCallback, useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import Doctor from './views/Doctor'
import Library from './views/Library'
import Install from './views/Install'
import Contribute from './views/Contribute'
import Setup from './views/Setup'
import About, { License } from './views/About'
import Guide from './views/Guide'
import MenuBar from './views/MenuBar'
import type { Dialog } from './lib/about'
import { SEEN_KEY, shouldOpen, type Access } from './lib/access'

import { MODES, MODE_KEY, nextTab, savedMode, type AppStatus, type Mode, type Tab } from './lib/steps'

export default function App() {
  const [status, setStatus] = useState<AppStatus | null>(null)
  const [mode, setModeRaw] = useState<Mode>(() => savedMode(localStorage.getItem(MODE_KEY)))
  const setMode = (m: Mode) => {
    localStorage.setItem(MODE_KEY, m)
    setModeRaw(m)
  }
  const [tab, setTabRaw] = useState<Tab | null>(null)
  // Install and Check start fresh on every visit (no stale results).
  const [visit, setVisit] = useState(0)
  const setTab = useCallback((t: Tab) => {
    setTabRaw(t)
    setVisit((v) => v + 1)
  }, [])
  const refresh = useCallback(() => {
    invoke<AppStatus>('app_status')
      .then((s) => {
        setStatus(s)
        setTabRaw((t) => t ?? nextTab(s))
      })
      .catch(() => setTabRaw((t) => t ?? 'library'))
  }, [])
  useEffect(refresh, [refresh])

  // Setup & permissions: first launch, or when a needed permission is missing.
  const [dialog, setDialog] = useState<Dialog | null>(() => (localStorage.getItem(SEEN_KEY) !== '1' ? 'setup' : null))
  const [access, setAccess] = useState<Access | null>(null)
  useEffect(() => {
    if (localStorage.getItem(SEEN_KEY) !== '1') return
    invoke<Access>('access_check')
      .then((a) => {
        setAccess(a)
        // Don't replace a window the user has opened meanwhile.
        if (shouldOpen(a, true)) setDialog((d) => d ?? 'setup')
      })
      .catch(() => {})
  }, [])
  const closeSetup = useCallback(() => {
    localStorage.setItem(SEEN_KEY, '1')
    setDialog(null)
  }, [])
  const closeDialog = useCallback(() => setDialog(null), [])
  useEffect(() => {
    const k = (e: KeyboardEvent) => {
      if (e.key !== 'F1') return
      e.preventDefault()
      // The first-launch setup stays until it's closed.
      setDialog((d) => (d === 'setup' ? d : 'guide'))
    }
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  }, [])
  const missing = access?.sandboxed ? access.missing_required : 0

  const step = (id: Tab, n: number, label: string, done: boolean, note: string) => (
    <button className={`step ${tab === id ? 'active' : ''} ${done ? 'done' : ''}`} onClick={() => setTab(id)}>
      <span className="num">{done ? '✓' : n}</span>
      <span>
        {label}
        <span className="note">{note}</span>
      </span>
    </button>
  )
  const s = status
  return (
    <div className="app">
      <div className="app-head">
        <MenuBar onOpen={setDialog} />
        <nav className="topbar">
          <img src="/favicon.svg" alt="" width={22} height={22} />
          <strong>Lensfun Manager</strong>
          <div className="modes" role="group" aria-label="Mode">
            {MODES.map((m) => (
              <button key={m.id} className={mode === m.id ? 'active' : ''} aria-pressed={mode === m.id} title={m.what} onClick={() => setMode(m.id)}>
                {m.label}
              </button>
            ))}
          </div>
          <div className="steps-bar" hidden={mode !== 'import'}>
            {step('library', 1, 'Profiles', !!s && s.profiles > 0, !s ? '' : s.profiles > 0 ? `${s.profiles} added` : 'add your LCP files')}
            <span className="arrow">→</span>
            {step('install', 2, 'Install', !!s && s.installed && s.pending === 0, !s ? '' : s.installed && s.pending > 0 ? `${s.pending} waiting` : s.installed ? 'in ART, RawTherapee, darktable' : 'not installed yet')}
            <span className="arrow">→</span>
            {step('check', 3, 'Check', false, 'with a photo')}
          </div>
          {missing > 0 && (
            <button className="link setup-link warn" onClick={() => setDialog('setup')}>
              ⚠ {missing} permission{missing > 1 ? 's' : ''} missing
            </button>
          )}
        </nav>
      </div>
      {dialog === 'setup' && <Setup onClose={closeSetup} onLoaded={setAccess} />}
      {dialog === 'guide' && <Guide onClose={closeDialog} />}
      {dialog === 'about' && <About onClose={closeDialog} onLicense={() => setDialog('license')} />}
      {dialog === 'license' && <License onClose={closeDialog} />}
      <main>
        {/* All stay mounted so switching keeps their state. */}
        <div hidden={mode !== 'import' || tab !== 'library'}>
          <Library installed={!!status?.installed} pending={status?.pending ?? 0} onGo={setTab} onChanged={refresh} />
        </div>
        <div hidden={mode !== 'import' || tab !== 'install'}>
          <Install key={tab === 'install' ? `i${visit}` : 'i'} active={mode === 'import' && tab === 'install'} onGo={setTab} onChanged={refresh} />
        </div>
        <div hidden={mode !== 'import' || tab !== 'check'}>
          <Doctor key={tab === 'check' ? `c${visit}` : 'c'} active={mode === 'import' && tab === 'check'} onGo={setTab} onChanged={refresh} />
        </div>
        <div hidden={mode !== 'contribute'}>
          <Contribute active={mode === 'contribute'} />
        </div>
      </main>
    </div>
  )
}
