// Mirrors lfm_core::library (serde output).

export interface Corrections {
  distortion: boolean
  tca: boolean
  vignetting: boolean
}

export interface Summary {
  worst_px: number | null
  models: string[]
  focals: number
  tca: number
  vignetting: number
  missing: string[]
  notes: string[]
  errors: string[]
}

export interface Learned {
  exif_name: string
  camera: string
  photo: string
  focal: number | null
  when: number
}

export interface Profile {
  id: string
  maker: string
  model: string
  other_names: string[]
  mount: string
  mount_confirmed: boolean
  crop: number
  source: { kind: 'lcp' | 'xml'; file: string; original: string; lens: string | null }
  corrections: Corrections
  size: [number, number]
  learned: Learned[]
  summary: Summary
  added: number
}

export interface LibState {
  configured: boolean
  dir: string
  default_dir: string
  exists: boolean
  profiles: Profile[]
  build_v1: string
  build_v1_exists: boolean
  error: string | null
  warning: string | null
}

export interface Candidate {
  name: string
  maker: string
  model: string
  other_names: string[]
  mount: string
  mount_guessed: boolean
  crop: number
  source_kind: 'lcp' | 'xml'
  source_file: string
  source_lens: string | null
  size: [number, number]
  corrections: Corrections
  summary: Summary
  report: string
  duplicate_of: string | null
}

export interface CamHit {
  maker: string
  model: string
  mount: string
  cropfactor: number
  score: number
}

export interface LearnResult {
  image: { file: string; make: string; model: string; lens: string; focal: number | null }
  camera: CamHit | null
  camera_from: string | null
  matches: { id: string; score: number; why: string }[]
}

export interface AppCheck {
  app: string
  loads: boolean
  lenses_loaded: number
  messages: string[]
  selected: string | null
  selected_is_ours: boolean
  skipped: string | null
  stock_clashes: { ours: string; stock: string; same_maker: boolean }[]
}

export interface ValidateResult {
  build: { v1: string; v2: string; lenses: number; changed: boolean; errors: [string, string][] }
  photo_lens: string | null
  apps: AppCheck[]
}

export type SourceChoice = 'lcp' | 'xml' | 'both'

/** Mount names as Lensfun's stock database spells them. */
export const MOUNTS = ['Leica M', 'Leica L', 'Leica R', 'Leica S']

/** Colour class for a worst-case fitting error in pixels. */
export function errClass(px: number | null): 'ok' | 'warn' | 'bad' | '' {
  if (px === null) return ''
  if (px < 0.5) return 'ok'
  if (px < 2) return 'warn'
  return 'bad'
}

export function fmtPx(px: number | null): string {
  if (px === null) return '–'
  return px < 0.005 ? '<0.01 px' : `${px.toFixed(2)} px`
}

/** "7864x5200" (or with ×) to a size; empty means "the source's own". */
export function parseSize(s: string): [number, number] | null | 'invalid' {
  const t = s.trim()
  if (!t) return null
  const m = /^(\d+)\s*[x×X]\s*(\d+)$/.exec(t)
  if (!m) return 'invalid'
  const w = Number(m[1])
  const h = Number(m[2])
  return w > 0 && h > 0 ? [w, h] : 'invalid'
}

/** Which source choices make sense for the picked files. */
export function sourceOptions(paths: string[]): SourceChoice[] {
  const xml = paths.some((p) => p.toLowerCase().endsWith('.xml'))
  const lcp = paths.some((p) => !p.toLowerCase().endsWith('.xml'))
  const out: SourceChoice[] = []
  if (lcp) out.push('lcp')
  if (xml) out.push('xml')
  if (lcp && xml) out.push('both')
  return out
}

export function correctionsLabel(c: Corrections): string {
  const parts = [c.distortion && 'distortion', c.tca && 'TCA', c.vignetting && 'vignetting'].filter(Boolean)
  return parts.length ? parts.join(', ') : 'none'
}

/** Adobe's LCP profiles found under Wine/Bottles/Lutris (lib_adobe). */
export interface AdobeMaker {
  name: string
  paths: string[]
  count: number
}
export interface AdobeSource {
  label: string
  also_in: string[]
  dir: string
  count: number
  makers: AdobeMaker[]
}
export interface AdobeFound {
  sources: AdobeSource[]
  suggested: string[]
}

export const LINKS = {
  dngConverter: 'https://helpx.adobe.com/camera-raw/desktop/dng-and-file-formats/adobe-dng-converter.html',
  rawpedia: 'https://rawpedia.rawtherapee.com/Getting_LCP_lens_profiles',
}
