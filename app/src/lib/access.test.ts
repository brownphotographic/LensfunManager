import { describe, expect, it } from 'vitest'
import { needed, optionalMissing, shouldOpen, verdict, type Access, type AccessItem } from './access'

const item = (x: Partial<AccessItem>): AccessItem => ({ label: 'x', why: '', path: '~/x', need: 'read_write', required: true, state: 'ok', grant: '~/x', flatseal: '', command: 'flatpak override …', ...x })
const acc = (items: AccessItem[], sandboxed = true): Access => ({ sandboxed, app_id: 'id', items, fix_commands: [], missing_required: items.filter((i) => i.required && i.state !== 'ok').length })

describe('setup guide', () => {
  it('opens on first launch, and later only when something needed is missing', () => {
    expect(shouldOpen(null, false)).toBe(true)
    expect(shouldOpen(acc([item({})]), true)).toBe(false)
    expect(shouldOpen(acc([item({ state: 'missing' })]), true)).toBe(true)
    expect(shouldOpen(acc([item({ required: false, state: 'missing' })]), true)).toBe(false)
    expect(shouldOpen(acc([], false), true)).toBe(false)
  })
  it('leads with the verdict', () => {
    expect(verdict(acc([], false)).title).toBe('Nothing to set up')
    expect(verdict(acc([item({})])).tone).toBe('ok')
    const v = verdict(acc([item({ state: 'missing' }), item({ state: 'read_only' })]))
    expect(v.title).toBe('2 permissions missing')
    expect(v.next).toContain('reopen')
    expect(verdict(acc([item({}), item({ required: false, state: 'missing' })])).next).toContain('other drive')
  })
  it('splits needed from optional', () => {
    const a = acc([item({ state: 'missing' }), item({ required: false, state: 'missing' }), item({})])
    expect(needed(a).length).toBe(1)
    expect(optionalMissing(a).length).toBe(1)
  })
})
