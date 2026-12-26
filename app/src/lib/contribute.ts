// Contribute a lens to Lensfun (crates/lfm-core/src/contribute.rs).

export type Kind = 'distortion' | 'tca' | 'vignetting'

export interface Photo {
  path: string
  make: string
  model: string
  lens_make: string
  lens: string | null
  focal: number | null
  aperture: number | null
  /** The camera's estimate; a hint only. */
  aperture_guess?: number | null
  iso: number | null
  has_location: boolean
  bytes: number
}

/** `focal` and `aperture`: filled in by the user where the EXIF has none. */
export interface Shot {
  kind: Kind
  photo: Photo
  focal: number | null
  aperture: number | null
}

export interface Known {
  maker: string
  model: string
  distortion: boolean
  tca: boolean
  vignetting: boolean
}

export interface LensInfo {
  focal: [number, number] | null
  widest: number | null
  coverage: { database_date: number | null; found: Known | null; similar: Known[] }
}

export interface Group {
  kind: Kind
  state: 'empty' | 'incomplete' | 'complete'
  photos: number
  todo: string[]
  tips: string[]
}

export interface Check {
  plan: { focals: number[]; apertures: number[] }
  groups: Group[]
  problems: string[]
  ready: boolean
  camera: string | null
  files: number
  bytes: number
  with_location: number
  comment: string
  file_name: string
}

export interface Packaged {
  path: string
  files: number
  bytes: number
}

export const LINKS = {
  upload: 'https://wilson.bronger.org/calibration',
  examples: 'https://wilson.bronger.org/calibration/target_tips',
  coverage: 'https://wilson.bronger.org/lensfun_coverage.html',
  tutorial: 'https://pixls.us/articles/create-lens-calibration-data-for-lensfun/',
  license: 'https://creativecommons.org/licenses/by-sa/3.0/',
}

export const RAW = ['3fr', 'arw', 'cr2', 'cr3', 'crw', 'dcr', 'dng', 'erf', 'fff', 'iiq', 'kdc', 'mef', 'mos', 'mrw', 'nef', 'nrw', 'orf', 'pef', 'raf', 'raw', 'rw2', 'rwl', 'sr2', 'srf', 'srw', 'x3f']

/** The form as typed; kept between sessions, since taking the photos can take days. */
export interface Draft {
  model: string
  focalMin: string
  focalMax: string
  widest: string
  narrowest: string
  reuse: boolean
  shots: Shot[]
}

export const EMPTY: Draft = { model: '', focalMin: '', focalMax: '', widest: '', narrowest: '16', reuse: true, shots: [] }
export const DRAFT_KEY = 'lfm.contribute'

export function loadDraft(s: string | null): Draft {
  try {
    const d = JSON.parse(s ?? '') as Partial<Draft>
    return { ...EMPTY, ...d, shots: Array.isArray(d.shots) ? d.shots : [] }
  } catch {
    return EMPTY
  }
}

/** A typed number, with a decimal comma or point; 0 when it isn't one. */
export function num(s: string): number {
  const v = Number(s.trim().replace(/^f\/?/i, '').replace(',', '.'))
  return Number.isFinite(v) && v > 0 ? v : 0
}

export function request(d: Draft) {
  const focalMin = num(d.focalMin)
  return {
    lens: { model: d.model.trim(), focalMin, focalMax: num(d.focalMax) || focalMin, widest: num(d.widest), narrowest: num(d.narrowest) },
    shots: d.shots,
    reuseForTca: d.reuse,
  }
}

/** Adds photos to one group; one already in it is updated, keeping what was typed. */
export function addPhotos(shots: Shot[], kind: Kind, photos: Photo[]): Shot[] {
  const out = [...shots]
  for (const photo of photos) {
    const i = out.findIndex((s) => s.kind === kind && s.photo.path === photo.path)
    if (i >= 0) out[i] = { ...out[i], photo }
    else out.push({ kind, photo, focal: null, aperture: null })
  }
  return out
}

export function size(bytes: number): string {
  return bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`
}

export function fileName(path: string): string {
  return path.split('/').pop() ?? path
}

export const KIND_LABEL: Record<Kind, string> = { distortion: 'Distortion', tca: 'Colour fringing (TCA)', vignetting: 'Vignetting' }

export function hasText(k: Known): string {
  const has = (['distortion', 'tca', 'vignetting'] as const).filter((x) => k[x]).map((x) => (x === 'tca' ? 'colour fringing' : x))
  return has.length ? has.join(', ') : 'no corrections'
}

export function missing(k: Known): string[] {
  return (['distortion', 'tca', 'vignetting'] as const).filter((x) => !k[x]).map((x) => (x === 'tca' ? 'colour fringing' : x))
}
