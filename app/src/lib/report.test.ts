import { describe, expect, it } from 'vitest'
import { exportContents, exportFileName, findingsFor, readnessLabel, sortFindings, verdict, type AppReport, type Finding, type Report } from './report'

const f = (severity: Finding['severity'], title: string, app: string | null = null): Finding => ({ severity, title, app, detail: '', fix: null })

const app = (over: Partial<AppReport>): AppReport =>
  ({
    label: 'ART 1.26.12 (AppImage)',
    install: {} as AppReport['install'],
    build: null,
    sources: [],
    xml_status: null,
    probe: null,
    probe_skipped: null,
    auto: null,
    whatifs: [],
    deploy: { dir: null, format: 1, method: '', reachable_now: false, note: '' },
    ...over,
  }) as AppReport

describe('findings', () => {
  it('sorts most severe first, stable', () => {
    const s = sortFindings([f('info', 'a'), f('error', 'b'), f('ok', 'c'), f('error', 'd')])
    expect(s.map((x) => x.title)).toEqual(['b', 'd', 'a', 'c'])
  })
  it('filters by app', () => {
    const all = [f('info', 'general'), f('error', 'art', 'ART'), f('ok', 'rt', 'RT')]
    expect(findingsFor(all, 'ART').map((x) => x.title)).toEqual(['art'])
    expect(findingsFor(all, null).map((x) => x.title)).toEqual(['general'])
  })
})

describe('verdict', () => {
  it('auto-match wins', () => {
    const a = app({ auto: { selected_is_target: true } as AppReport['auto'], xml_status: { state: 'visible', via: 'x' } })
    expect(verdict(a)).toEqual({ tone: 'ok', text: 'Auto-selects your profile' })
  })
  it('rejected and not read are errors', () => {
    expect(verdict(app({ xml_status: { state: 'rejected', via: 'x', reason: 'v2' } })).tone).toBe('error')
    expect(verdict(app({ xml_status: { state: 'not_read', found_in: [], reason: '' } })).text).toBe('Profile never read')
  })
  it('labels readness', () => {
    expect(readnessLabel('read')).toBe('reads')
    expect(readnessLabel('not_read')).toBe('ignores')
  })
})

describe('export', () => {
  it('names files by local date and time', () => {
    expect(exportFileName(new Date(2026, 11, 24, 9, 5))).toBe('lensfun-doctor-2026-12-24-0905.txt')
    expect(exportFileName(new Date(2026, 0, 2, 13, 45), 'json')).toBe('lensfun-doctor-2026-01-02-1345.json')
  })
  it('writes JSON only for .json paths', () => {
    const r = { summary: ['x'] } as unknown as Report
    expect(exportContents('/tmp/a.txt', 'TEXT', r)).toBe('TEXT')
    expect(exportContents('/tmp/a.JSON', 'TEXT', r)).toBe('{\n  "summary": [\n    "x"\n  ]\n}\n')
  })
})
