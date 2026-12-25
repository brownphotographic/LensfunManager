import { describe, expect, it } from 'vitest'
import { changes, confirmText, plainSummary, type Plan , countChanges, countsText, rowChange, type ProfileRow, type RowState, bulk, matches, makerShort, type RowFilter, type View, type Choice, NO_FILTER, focalText} from './install'

const plan: Plan = {
  uninstall: false,
  blockers: [],
  notes: [],
  fingerprint: 'x',
  installed: false,
  installed_at: null,
  profiles: [],
  actions: [
    { item: { kind: 'link', path: '/a', target: '/b' }, status: 'create', reason: null, apps: ['RT'], summary: 'link /a → /b', details: [] },
    { item: { kind: 'link', path: '/c', target: '/b' }, status: 'unchanged', reason: null, apps: [], summary: 'link /c', details: [] },
    { item: { kind: 'link', path: '/d', target: '/b' }, status: 'blocked', reason: 'not ours', apps: [], summary: 'link /d', details: [] },
  ],
}

describe('install plan helpers', () => {
  it('counts only real changes', () => {
    expect(changes(plan).map((a) => a.summary)).toEqual(['link /a → /b'])
  })
  it('confirmation lists exactly the changes', () => {
    expect(confirmText(plan)).toBe('Install now?\n• link /a → /b')
    expect(confirmText({ ...plan, uninstall: true })).toMatch(/^Undo the install:/)
  })
})

describe('plainSummary', () => {
  it('groups the exact changes per app in plain words', () => {
    const p: Plan = {
      ...plan,
      actions: [
        { item: { kind: 'art_db', dir: '/d', stock: '/s', stock_ts: 1, files: [] }, status: 'create', reason: null, apps: ['ART 1.26.12 (AppImage)', 'ART 1.26.7 (extracted AppImage)'], summary: '', details: [] },
        { item: { kind: 'option', file: '/o', group: 'Lensfun', key: 'DBDirectory', old: 'x', new: '/d', backup: null }, status: 'update', reason: null, apps: ['ART 1.26.12 (AppImage)'], summary: '', details: [] },
        { item: { kind: 'link', path: '/l', target: '/b' }, status: 'unchanged', reason: null, apps: ['RawTherapee 5.13 (native)', 'darktable 5.6.1 (native)'], summary: '', details: [] },
      ],
    }
    const s = plainSummary(p)
    expect(s.map((l) => [l.apps, l.done])).toEqual([
      ['ART', false],
      ['RawTherapee, darktable', true],
    ])
  })
})

describe('profile choices', () => {
  const row = (id: string, state: RowState): ProfileRow => ({ id, maker: 'Leica Camera AG', model: id, mount: 'Leica M', state, default: state === 'removed' ? 'nothing' : 'library', choice: 'library', replaces_builtin: null, other_names: [], worst_px: 0.1, distortion: true, tca: false, vignetting: false, focal_min: 50, focal_max: 50 })
  const plan = (rows: ProfileRow[], actions: Plan['actions'] = []): Plan => ({ uninstall: false, blockers: [], notes: [], fingerprint: 'f', installed: true, installed_at: 1, actions, profiles: rows })

  it('says what each choice does to the apps', () => {
    expect(rowChange('new', 'library')).toBe('add')
    expect(rowChange('new', 'nothing')).toBe(null)
    expect(rowChange('same', 'library')).toBe(null)
    expect(rowChange('same', 'nothing')).toBe('remove')
    expect(rowChange('changed', 'library')).toBe('overwrite')
    expect(rowChange('changed', 'installed')).toBe(null)
    expect(rowChange('removed', 'nothing')).toBe('remove')
    expect(rowChange('removed', 'installed')).toBe(null)
  })

  it('counts changes from the defaults and the user choices', () => {
    const p = plan([row('a', 'new'), row('b', 'new'), row('c', 'changed'), row('d', 'same')])
    expect(countChanges(p, {})).toMatchObject({ add: 2, overwrite: 1, remove: 0, total: 3 })
    expect(countsText(countChanges(p, {}))).toBe('add 2, overwrite 1')
    const c = countChanges(p, { a: 'nothing', b: 'nothing', c: 'installed' })
    expect(c.total).toBe(0)
  })

  it('counts app setup but not the file updates that follow from choices', () => {
    const p = plan([row('a', 'same')], [
      { item: { kind: 'copy', path: '/i', source: '/b', hash: 'h' }, status: 'update', reason: null, apps: [], summary: '', details: [] },
      { item: { kind: 'link', path: '/l', target: '/i' }, status: 'update', reason: null, apps: [], summary: 'relink', details: [] },
    ])
    expect(countChanges(p, {})).toMatchObject({ setup: 1, total: 1 })
    expect(confirmText(p)).toContain('• relink')
  })
})

describe('selection', () => {
  const row = (id: string, state: RowState, extra: Partial<ProfileRow> = {}): ProfileRow => ({ id, maker: 'Leica Camera AG', model: id, mount: 'Leica M', state, default: state === 'removed' ? 'nothing' : 'library', choice: 'library', replaces_builtin: null, other_names: [], worst_px: 0.1, distortion: true, tca: false, vignetting: false, focal_min: 50, focal_max: 50, ...extra })
  const rows = [row('new1', 'new'), row('inst', 'same', { replaces_builtin: 'Leica Camera AG Elmarit-M 1:2.8/28 Asph.' }), row('chg', 'changed'), row('gone', 'removed'), row('vm', 'new', { maker: 'Voigtlander', mount: 'Sony E' })]
  const f = (view: View, more: Partial<RowFilter> = {}): RowFilter => ({ view, maker: '', mount: '', text: '', ...more })

  it('selects into the apps and unselects out of them', () => {
    const all = bulk({}, rows, true)
    expect(all).toEqual({ new1: 'library', inst: 'library', chg: 'library', gone: 'installed', vm: 'library' })
    const none = bulk({}, rows, false)
    expect(Object.values(none).every((c) => c === 'nothing')).toBe(true)
    const p = { uninstall: false, blockers: [], notes: [], fingerprint: 'f', installed: true, installed_at: 1, actions: [], profiles: rows }
    expect(countChanges(p, none)).toMatchObject({ add: 0, remove: 3 })
    expect(countChanges(p, all)).toMatchObject({ add: 2, overwrite: 1, remove: 0 })
  })

  it('filters combine view, maker, mount and text', () => {
    const shown = (fl: RowFilter, ch: Record<string, Choice> = {}) => rows.filter((r) => matches(r, ch[r.id] ?? r.default, fl)).map((r) => r.id)
    expect(shown(f('builtin'))).toEqual(['inst'])
    expect(shown(f('same'))).toEqual(['inst'])
    expect(shown(f('new', { maker: 'Voigtlander' }))).toEqual(['vm'])
    expect(shown(f('all', { mount: 'Sony E' }))).toEqual(['vm'])
    expect(shown(f('waiting'))).toEqual(['new1', 'chg', 'gone', 'vm'])
    expect(shown(f('unselected'), { new1: 'nothing' })).toEqual(['new1', 'gone'])
    expect(shown(f('all', { text: 'chg' }))).toEqual(['chg'])
    expect(makerShort('Leica Camera AG')).toBe('Leica')
  })
})

describe('more filters', () => {
  const base: ProfileRow = { id: 'x', maker: 'Leica Camera AG', model: 'Summilux-M 1:1.4/50 ASPH.', mount: 'Leica M', state: 'same', default: 'library', choice: 'library', replaces_builtin: null, other_names: ['Leica SUMMILUX-M 50 mm f/1.4 ASPH.'], worst_px: 0.14, distortion: true, tca: false, vignetting: false, focal_min: 50, focal_max: 50 }
  const zoom: ProfileRow = { ...base, other_names: [], id: 'z', model: 'Vario-Elmar-R 1:4/80-200', worst_px: 1.3, tca: true, vignetting: true, focal_min: 80, focal_max: 200 }
  const unknown: ProfileRow = { ...base, other_names: [], id: 'u', model: 'Old', worst_px: null, focal_min: null, focal_max: null }
  const ids = (f: Partial<RowFilter>) => [base, zoom, unknown].filter((r) => matches(r, 'library', { ...NO_FILTER, ...f })).map((r) => r.id)

  it('searches every word in any name', () => {
    expect(ids({ text: 'summilux 50' })).toEqual(['x'])
    expect(ids({ text: '50 SUMMILUX' })).toEqual(['x'])
    expect(ids({ text: 'f/1.4 asph' })).toEqual(['x'])
    expect(ids({ text: '80-200' })).toEqual(['z'])
    expect(ids({ text: 'noctilux' })).toEqual([])
  })
  it('filters by accuracy', () => {
    expect(ids({ accuracy: 'lt0.5' })).toEqual(['x'])
    expect(ids({ accuracy: 'ge1' })).toEqual(['z'])
    expect(ids({ accuracy: 'unknown' })).toEqual(['u'])
  })
  it('filters by corrections', () => {
    expect(ids({ corrects: 'all3' })).toEqual(['z'])
    expect(ids({ corrects: 'dist_only' })).toEqual(['x', 'u'])
    expect(ids({ corrects: 'no_vign' })).toEqual(['x', 'u'])
  })
  it('filters by focal length', () => {
    expect(ids({ focal: 'prime' })).toEqual(['x'])
    expect(ids({ focal: 'zoom' })).toEqual(['z'])
    expect(ids({ focal: 'normal' })).toEqual(['x'])
    expect(ids({ focal: 'short_tele' })).toEqual(['z'])
    expect(ids({ focal: 'tele' })).toEqual(['z'])
    expect(focalText(zoom)).toBe('80–200 mm')
    expect(focalText(base)).toBe('50 mm')
  })
})
