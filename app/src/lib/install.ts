export type Status = 'create' | 'update' | 'remove' | 'unchanged' | 'blocked'

export type Item =
  | { kind: 'link'; path: string; target: string }
  | { kind: 'copy'; path: string; source: string; hash: string }
  | { kind: 'art_db'; dir: string; stock: string; stock_ts: number; files: string[] }
  | { kind: 'option'; file: string; group: string; key: string; old: string | null; new: string; backup: string | null }

export interface Action {
  item: Item
  status: Status
  reason: string | null
  apps: string[]
  summary: string
  details: string[]
}

export interface Plan {
  uninstall: boolean
  actions: Action[]
  blockers: string[]
  notes: string[]
  fingerprint: string
  installed: boolean
  installed_at: number | null
  profiles: ProfileRow[]
}

export type RowState = 'new' | 'same' | 'changed' | 'removed'
/** library = install the library's version; installed = keep what's installed; nothing = not installed. */
export type Choice = 'library' | 'installed' | 'nothing'

export interface ProfileRow {
  id: string
  maker: string
  model: string
  mount: string
  state: RowState
  default: Choice
  choice: Choice
  replaces_builtin: string | null
  other_names: string[]
  worst_px: number | null
  distortion: boolean
  tca: boolean
  vignetting: boolean
  focal_min: number | null
  focal_max: number | null
}

export const ROW_STATE_LABEL: Record<RowState, string> = {
  new: 'new',
  same: 'installed',
  changed: 'newer version than installed',
  removed: 'no longer in your profiles',
}

/** The choices offered per state, first = default. */
export const ROW_CHOICES: Record<RowState, { value: Choice; label: string }[]> = {
  new: [
    { value: 'library', label: 'Add' },
    { value: 'nothing', label: 'Skip' },
  ],
  same: [
    { value: 'library', label: 'Keep' },
    { value: 'nothing', label: 'Remove' },
  ],
  changed: [
    { value: 'library', label: 'Overwrite with the new version' },
    { value: 'installed', label: 'Keep the installed version' },
    { value: 'nothing', label: 'Remove' },
  ],
  removed: [
    { value: 'nothing', label: 'Remove from the apps' },
    { value: 'installed', label: 'Keep it installed' },
  ],
}

export type RowChange = 'add' | 'overwrite' | 'remove' | null

/** What a choice does to the apps (null = nothing changes). */
export function rowChange(state: RowState, choice: Choice): RowChange {
  if (choice === 'nothing') return state === 'new' ? null : 'remove'
  if (choice === 'library') return state === 'new' ? 'add' : state === 'changed' ? 'overwrite' : null
  return null
}

/** App setup still to do (links, the ART setting, first-time folders). Updates to
 * the installed file and ART's merged folder follow from the profile choices. */
export function setupChanges(p: Plan): Action[] {
  return changes(p).filter((a) => !((a.item.kind === 'copy' || a.item.kind === 'art_db') && a.status === 'update'))
}

export interface Counts {
  add: number
  overwrite: number
  remove: number
  setup: number
  total: number
}

export function countChanges(p: Plan, choices: Record<string, Choice>): Counts {
  const c: Counts = { add: 0, overwrite: 0, remove: 0, setup: setupChanges(p).length, total: 0 }
  for (const r of p.profiles) {
    const ch = rowChange(r.state, choices[r.id] ?? r.default)
    if (ch) c[ch]++
  }
  c.total = c.add + c.overwrite + c.remove + c.setup
  return c
}

/** "add 85, overwrite 1" */
export function countsText(c: Counts): string {
  const parts = [c.add && `add ${c.add}`, c.overwrite && `overwrite ${c.overwrite}`, c.remove && `remove ${c.remove}`].filter(Boolean)
  return parts.join(', ')
}

export interface InstallOut {
  install: Plan
  uninstall: Plan
}

export interface ApplyResult {
  done: string[]
  skipped: string[]
}

export interface Verified {
  app: string
  lens: string
  selected: string | null
  is_ours: boolean
}

export const STATUS_LABEL: Record<Status, string> = {
  create: 'create',
  update: 'change',
  remove: 'remove',
  unchanged: 'in place',
  blocked: 'left alone',
}

export const STATUS_CLASS: Record<Status, string> = {
  create: 'warn',
  update: 'warn',
  remove: 'warn',
  unchanged: 'ok',
  blocked: 'bad',
}

export function changes(p: Plan): Action[] {
  return p.actions.filter((a) => a.status === 'create' || a.status === 'update' || a.status === 'remove')
}

/** The text shown in the confirmation dialog: exactly what will be done. */
export function confirmText(p: Plan, choices: Record<string, Choice> = {}): string {
  if (p.uninstall) return ['Undo the install:', ...changes(p).map((a) => `• ${a.summary}`)].join('\n')
  const c = countChanges(p, choices)
  const lines = ['Install now?']
  if (countsText(c)) lines.push(`• Profiles: ${countsText(c)}`)
  lines.push(...setupChanges(p).map((a) => `• ${a.summary}`))
  return lines.join('\n')
}

export interface PlainLine {
  apps: string
  what: string
  done: boolean
  blocked: string | null
}

/** Strip the flavour/version suffix: "ART 1.26.12 (AppImage)" -> "ART". */
function appName(label: string): string {
  return label.split(' ')[0]
}

function uniq(xs: string[]): string[] {
  return [...new Set(xs)]
}

/** One line per app group, in plain words, from the exact plan. */
export function plainSummary(p: Plan): PlainLine[] {
  const out: PlainLine[] = []
  const art = p.actions.filter((a) => a.item.kind === 'art_db' || a.item.kind === 'option')
  if (art.length) {
    const blocked = art.find((a) => a.status === 'blocked')
    out.push({
      apps: uniq(art.flatMap((a) => a.apps.map(appName))).join(', ') || 'ART',
      what: 'gets its own lens database (its built-in lenses plus your profiles), and one setting in its options file is pointed at it. That file is backed up first.',
      done: art.every((a) => a.status === 'unchanged' || (a.item.kind === 'art_db' && a.status === 'update')),
      blocked: blocked?.reason ?? null,
    })
  }
  const links = p.actions.filter((a) => a.item.kind === 'link' || (a.item.kind === 'copy' && a.apps.length > 0))
  if (links.length) {
    const blocked = links.find((a) => a.status === 'blocked')
    out.push({
      apps: uniq(links.flatMap((a) => a.apps.map(appName))).join(', '),
      what: 'one file linking to your profiles is added to the folder they already read lenses from. Nothing else there is touched.',
      done: links.every((a) => a.status === 'unchanged' || (a.item.kind === 'copy' && a.status === 'update')),
      blocked: blocked?.reason ?? null,
    })
  }
  return out
}

/** "Selected" = in the apps after Install. */
export function isSelected(_r: ProfileRow, c: Choice): boolean {
  return c !== 'nothing'
}

/** The choice that selects or unselects a row: selecting installs the
 * library's version (or keeps the installed one if it left the library). */
export function selectChoice(r: ProfileRow, on: boolean): Choice {
  if (!on) return 'nothing'
  return r.state === 'removed' ? 'installed' : 'library'
}

export type View = 'all' | 'waiting' | 'new' | 'same' | 'changed' | 'removed' | 'builtin' | 'selected' | 'unselected'

export const VIEW_LABEL: Record<View, string> = {
  all: 'All profiles',
  waiting: "What's waiting",
  new: 'New',
  same: 'Already installed',
  changed: 'Newer versions',
  removed: 'Left your profiles',
  builtin: 'Replacing built-ins',
  selected: 'Selected',
  unselected: 'Not selected',
}

export type Accuracy = '' | 'lt0.5' | 'lt1' | 'lt2' | 'ge0.5' | 'ge1' | 'ge2' | 'unknown'
export const ACCURACY_LABEL: Record<Exclude<Accuracy, ''>, string> = {
  'lt0.5': 'under 0.5 px',
  lt1: 'under 1 px',
  lt2: 'under 2 px',
  'ge0.5': '0.5 px or worse',
  ge1: '1 px or worse',
  ge2: '2 px or worse',
  unknown: 'not known',
}

export type Corrects = '' | 'all3' | 'vign' | 'tca' | 'dist_only' | 'no_vign' | 'no_tca'
export const CORRECTS_LABEL: Record<Exclude<Corrects, ''>, string> = {
  all3: 'all three (D F V)',
  vign: 'with vignetting',
  tca: 'with fringing (TCA)',
  dist_only: 'distortion only',
  no_vign: 'no vignetting',
  no_tca: 'no fringing',
}

export type Focal = '' | 'prime' | 'zoom' | 'uw' | 'wide' | 'normal' | 'short_tele' | 'tele'
export const FOCAL_LABEL: Record<Exclude<Focal, ''>, string> = {
  prime: 'primes',
  zoom: 'zooms',
  uw: 'under 24 mm',
  wide: '24–35 mm',
  normal: '36–70 mm',
  short_tele: '71–135 mm',
  tele: 'over 135 mm',
}
const FOCAL_RANGE: Partial<Record<Focal, [number, number]>> = { uw: [0, 23.9], wide: [24, 35], normal: [35.1, 70], short_tele: [70.1, 135], tele: [135.1, 1e9] }

export interface RowFilter {
  view: View
  maker: string
  mount: string
  text: string
  accuracy?: Accuracy
  corrects?: Corrects
  focal?: Focal
}

export const NO_FILTER: RowFilter = { view: 'all', maker: '', mount: '', text: '', accuracy: '', corrects: '', focal: '' }

function accuracyOk(r: ProfileRow, a: Accuracy | undefined): boolean {
  if (!a) return true
  const px = r.worst_px
  if (a === 'unknown') return px === null
  if (px === null) return false
  const [op, n] = a.startsWith('lt') ? ['lt', Number(a.slice(2))] : ['ge', Number(a.slice(2))]
  return op === 'lt' ? px < n : px >= n
}

function correctsOk(r: ProfileRow, c: Corrects | undefined): boolean {
  switch (c) {
    case 'all3':
      return r.distortion && r.tca && r.vignetting
    case 'vign':
      return r.vignetting
    case 'tca':
      return r.tca
    case 'dist_only':
      return r.distortion && !r.tca && !r.vignetting
    case 'no_vign':
      return !r.vignetting
    case 'no_tca':
      return !r.tca
    default:
      return true
  }
}

function focalOk(r: ProfileRow, f: Focal | undefined): boolean {
  if (!f) return true
  const lo = r.focal_min
  const hi = r.focal_max ?? lo
  if (lo === null || hi === null) return false
  if (f === 'prime') return hi - lo < 0.5
  if (f === 'zoom') return hi - lo >= 0.5
  const [a, b] = FOCAL_RANGE[f]!
  return lo <= b && hi >= a
}

/** Search: every word must appear in the lens's names, maker or mount
 * ("summilux 50" finds "Summilux-M 1:1.4/50 ASPH."). */
export function textOk(r: ProfileRow, text: string): boolean {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean)
  if (!words.length) return true
  const hay = [r.model, ...r.other_names, r.maker, r.mount].join(' ').toLowerCase()
  return words.every((w) => hay.includes(w))
}

/** "21–35 mm", "50 mm" */
export function focalText(r: ProfileRow): string {
  if (r.focal_min === null) return ''
  const f = (n: number) => (Number.isInteger(n) ? String(n) : n.toFixed(1))
  return r.focal_max !== null && r.focal_max - r.focal_min >= 0.5 ? `${f(r.focal_min)}–${f(r.focal_max)} mm` : `${f(r.focal_min)} mm`
}

export function matches(r: ProfileRow, c: Choice, f: RowFilter): boolean {
  const v = f.view
  const okView =
    v === 'all' ||
    (v === 'waiting' && (r.state !== 'same' || rowChange(r.state, c) !== null)) ||
    (v === 'builtin' && !!r.replaces_builtin) ||
    (v === 'selected' && isSelected(r, c)) ||
    (v === 'unselected' && !isSelected(r, c)) ||
    v === r.state
  return (
    okView &&
    (!f.maker || r.maker === f.maker) &&
    (!f.mount || r.mount === f.mount) &&
    accuracyOk(r, f.accuracy) &&
    correctsOk(r, f.corrects) &&
    focalOk(r, f.focal) &&
    textOk(r, f.text)
  )
}

/** New choices with every row in `rows` selected or unselected. */
export function bulk(choices: Record<string, Choice>, rows: ProfileRow[], on: boolean): Record<string, Choice> {
  const next = { ...choices }
  for (const r of rows) next[r.id] = selectChoice(r, on)
  return next
}

/** A short label for a maker: "Leica Camera AG" -> "Leica". */
export function makerShort(m: string): string {
  return m.split(/\s+/)[0] || m
}
