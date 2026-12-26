/** What the user is here to do. Only Import has steps ①–③. */
export type Mode = 'import' | 'contribute'

export const MODE_KEY = 'lfm.mode'
export const MODES: { id: Mode; label: string; what: string }[] = [
  { id: 'import', label: 'Import', what: 'Convert LCP or XML profiles and use them in your photo apps' },
  { id: 'contribute', label: 'Contribute', what: 'Send calibration photos of a lens to the Lensfun project' },
]

export function savedMode(v: string | null): Mode {
  return MODES.find((m) => m.id === v)?.id ?? 'import'
}

export type Tab = 'library' | 'install' | 'check'

export interface AppStatus {
  configured: boolean
  profiles: number
  installed: boolean
  /** Profiles waiting for Install. */
  pending: number
}

/** The step to open on: the first one not done yet. */
export function nextTab(s: AppStatus | null): Tab {
  if (!s || !s.configured || s.profiles === 0) return 'library'
  if (!s.installed || s.pending > 0) return 'install'
  return 'check'
}
