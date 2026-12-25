// Types mirror lfm_core::doctor::Report (serde JSON). Only fields the UI uses.

export type Severity = 'error' | 'warning' | 'info' | 'ok'
export type Readness = 'read' | 'not_read' | 'fallback_only'

export interface Finding {
  severity: Severity
  app: string | null
  title: string
  detail: string
  fix: string | null
}

export interface FileView {
  name: string
  symlink_target: string | null
  db_version: number | null
  lenses: number
  cameras: number
  calib_models: string[]
  rejected: string | null
  is_target: boolean
}

export interface SourceView {
  shown: string
  role: string
  readness: Readness
  why: string
  exists: boolean
  timestamp: number
  file_count: number
  formats: number[]
  subdirs: string[]
  files: FileView[]
  rejected_groups: { reason: string; count: number; examples: string[] }[]
}

export interface LensHit {
  maker: string
  model: string
  mounts: string[]
  score: number
}

export interface CamHit {
  maker: string
  model: string
  mount: string
  cropfactor: number
  score: number
}

export interface FileCheck {
  path: string
  code: number
  lenses: number
  messages: string[]
}

export interface ProbeResult {
  ok: boolean
  error: string | null
  lens_count: number
  camera_count: number
  fallback_used: boolean
  file_checks: FileCheck[]
  listed: LensHit[]
  warnings: string[]
}

export interface AutoMatch {
  camera_query: [string, string]
  camera: CamHit | null
  lens_query: string
  attempts: string[]
  selected: LensHit | null
  others: LensHit[]
  selected_is_target: boolean
}

export interface WhatIf {
  label: string
  file: string
  selected: LensHit | null
  selected_is_target: boolean
  attempts: string[]
}

export type XmlStatus =
  | { state: 'visible'; via: string }
  | { state: 'rejected'; via: string; reason: string }
  | { state: 'not_read'; found_in: string[]; reason: string }
  | { state: 'not_present' }

export interface LibInfo {
  shown: string
  version: string | null
  provenance: string
}

export interface AppReport {
  label: string
  install: {
    app: 'art' | 'rawtherapee' | 'darktable'
    flavour: 'native' | 'flatpak' | 'appimage' | 'extracted'
    location: string
    version: string | null
    lib: LibInfo | null
    options_files: string[]
    db_setting: { value: string; source: string } | null
    rule_source: string
    launchers: { desktop_file: string; name: string }[]
  }
  build: { max_db: number; conf_datadir: string; system_updates: string } | null
  sources: SourceView[]
  xml_status: XmlStatus | null
  probe: ProbeResult | null
  probe_skipped: string | null
  auto: AutoMatch | null
  whatifs: WhatIf[]
  deploy: { dir: string | null; format: number; method: string; reachable_now: boolean; note: string }
}

export interface ImageId {
  file: string
  make: string
  model: string
  lens_make: string
  lens: string
  focal: number | null
}

export interface Overview {
  status: 'ready' | 'action' | 'problem'
  headline: string
  apps: { app: string; state: 'ok' | 'warn' | 'bad'; line: string }[]
  steps: { title: string; detail: string; tab: 'library' | 'install' | null; profile: string | null }[]
  notes: string[]
}

export const STATE_MARK = { ok: '✓', warn: '•', bad: '✗' } as const
export const TAB_LABEL = { library: '① Profiles', install: '② Install' } as const

export interface Report {
  overview: Overview
  tool_version: string
  image: ImageId | null
  folder_scan: [ImageId, number][]
  xml: {
    shown: string
    resolved: string
    summary_version: number | null
    lenses: number
    calib_models: string[]
    parse_error: string | null
    candidates: { models: string[]; mounts: string[]; line: number }[]
    auto_selected: boolean
  } | null
  library: { dir: string; exists: boolean; profiles: number }
  apps: AppReport[]
  findings: Finding[]
  summary: string[]
}

const ORDER: Record<Severity, number> = { error: 0, warning: 1, info: 2, ok: 3 }

/** Most severe first; stable within a severity. */
export function sortFindings(f: Finding[]): Finding[] {
  return f.map((x, i) => [x, i] as const).sort((a, b) => ORDER[a[0].severity] - ORDER[b[0].severity] || a[1] - b[1]).map(([x]) => x)
}

export function findingsFor(f: Finding[], app: string | null): Finding[] {
  return sortFindings(f.filter((x) => x.app === app))
}

/** One-word verdict for an app card's header. */
export function verdict(a: AppReport): { tone: Severity; text: string } {
  if (a.auto?.selected_is_target) return { tone: 'ok', text: 'Auto-selects your profile' }
  const s = a.xml_status
  if (s?.state === 'visible') return { tone: a.auto ? 'warning' : 'ok', text: a.auto ? 'Loads, but no auto-match' : 'Profile loads' }
  if (s?.state === 'rejected') return { tone: 'error', text: 'Profile rejected' }
  if (s?.state === 'not_read' || s?.state === 'not_present') return { tone: 'error', text: 'Profile never read' }
  return { tone: 'info', text: 'No profile selected' }
}

export function readnessLabel(r: Readness): string {
  return r === 'read' ? 'reads' : r === 'fallback_only' ? 'fallback' : 'ignores'
}

export function flavourLabel(f: AppReport['install']['flavour']): string {
  return { native: 'Native', flatpak: 'Flatpak', appimage: 'AppImage', extracted: 'Extracted AppImage' }[f]
}

/** `lensfun-doctor-2026-12-24-1214.txt` (local time). */
export function exportFileName(d: Date, ext: 'txt' | 'json' = 'txt'): string {
  const p = (n: number) => String(n).padStart(2, '0')
  return `lensfun-doctor-${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}.${ext}`
}

/** What to write for a chosen path: full JSON report for `.json`, else the text diagnosis. */
export function exportContents(path: string, text: string, report: Report): string {
  return path.toLowerCase().endsWith('.json') ? JSON.stringify(report, null, 2) + '\n' : text
}
