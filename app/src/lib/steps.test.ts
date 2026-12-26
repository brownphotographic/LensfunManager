import { describe, expect, it } from 'vitest'
import { nextTab, savedMode } from './steps'

describe('nextTab', () => {
  it('opens on the first step not done', () => {
    expect(nextTab(null)).toBe('library')
    expect(nextTab({ configured: false, profiles: 0, installed: false, pending: 0 })).toBe('library')
    expect(nextTab({ configured: true, profiles: 0, installed: false, pending: 0 })).toBe('library')
    expect(nextTab({ configured: true, profiles: 3, installed: false, pending: 0 })).toBe('install')
    expect(nextTab({ configured: true, profiles: 3, installed: true, pending: 0 })).toBe('check')
    expect(nextTab({ configured: true, profiles: 3, installed: true, pending: 2 })).toBe('install')
  })
})

describe('savedMode', () => {
  it('starts in Import unless another known mode was saved', () => {
    expect(savedMode(null)).toBe('import')
    expect(savedMode('gone')).toBe('import')
    expect(savedMode('contribute')).toBe('contribute')
  })
})
