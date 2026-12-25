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
