// What the Flatpak sandbox lets the app reach (crates/lfm-core/src/access.rs).

export type Need = 'read' | 'read_write' | 'host'
export type AccessState = 'ok' | 'missing' | 'read_only' | 'not_present'

export interface AccessItem {
  label: string
  why: string
  path: string | null
  need: Need
  required: boolean
  state: AccessState
  grant: string
  flatseal: string
  command: string
}

export interface Access {
  sandboxed: boolean
  app_id: string
  items: AccessItem[]
  fix_commands: string[]
  missing_required: number
}

export const SEEN_KEY = 'lfm.setupSeen'
export const FLATSEAL_URL = 'https://flathub.org/apps/com.github.tchx84.Flatseal'

/** Open the guide on first launch, and whenever something needed is missing. */
export function shouldOpen(a: Access | null, seen: boolean): boolean {
  return !seen || (!!a && a.sandboxed && a.missing_required > 0)
}

export function needed(a: Access): AccessItem[] {
  return a.items.filter((i) => i.required && i.state !== 'ok')
}

export function optionalMissing(a: Access): AccessItem[] {
  return a.items.filter((i) => !i.required && i.state !== 'ok')
}

/** Headline and next step, verdict first. */
export function verdict(a: Access): { tone: 'ok' | 'warning'; title: string; next: string } {
  if (!a.sandboxed) {
    return { tone: 'ok', title: 'Nothing to set up', next: 'This copy of Lensfun Manager runs outside Flatpak, so it can already reach every folder it needs.' }
  }
  const n = needed(a)
  if (n.length === 0) {
    const opt = optionalMissing(a)
    return {
      tone: 'ok',
      title: 'Lensfun Manager can reach everything it needs',
      next: opt.length ? `If your photos are on another drive, see “Photos on other drives” below.` : 'You can close this and start with ① Profiles.',
    }
  }
  return {
    tone: 'warning',
    title: `${n.length} permission${n.length > 1 ? 's' : ''} missing`,
    next: `Grant ${n.length > 1 ? 'them' : 'it'} with Flatseal or the command${n.length > 1 ? 's' : ''} below, then close and reopen Lensfun Manager. Permissions take effect when it starts.`,
  }
}

export const STATE_LABEL: Record<AccessState, string> = {
  ok: 'can reach',
  missing: 'no access',
  read_only: 'read-only, needs write',
  not_present: 'not on this computer',
}
