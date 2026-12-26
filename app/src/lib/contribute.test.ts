import { describe, expect, it } from 'vitest'
import { EMPTY, addPhotos, loadDraft, missing, num, request, size, type Photo } from './contribute'

const photo = (path: string): Photo => ({ path, make: '', model: '', lens_make: '', lens: null, focal: null, aperture: null, iso: null, has_location: false, bytes: 1 })

describe('contribute', () => {
  it('reads typed numbers', () => {
    expect(num('f/2,8')).toBe(2.8)
    expect(num(' 50 ')).toBe(50)
    expect(num('')).toBe(0)
    expect(num('abc')).toBe(0)
  })
  it('treats an empty long end as a prime', () => {
    expect(request({ ...EMPTY, model: ' X ', focalMin: '50', widest: '1.4' }).lens).toEqual({ model: 'X', focalMin: 50, focalMax: 50, widest: 1.4, narrowest: 16 })
  })
  it('adds a photo once per group and keeps typed values', () => {
    const a = addPhotos([], 'distortion', [photo('/a'), photo('/b')])
    a[0].focal = 50
    const b = addPhotos(a, 'distortion', [photo('/a')])
    expect(b.length).toBe(2)
    expect(b[0].focal).toBe(50)
    expect(addPhotos(b, 'tca', [photo('/a')]).length).toBe(3)
  })
  it('survives a damaged draft', () => {
    expect(loadDraft(null)).toEqual(EMPTY)
    expect(loadDraft('{"model":"X","shots":3}')).toEqual({ ...EMPTY, model: 'X' })
  })
  it('formats', () => {
    expect(size(2.5e9)).toBe('2.5 GB')
    expect(size(4.4e7)).toBe('44 MB')
    expect(missing({ maker: '', model: '', distortion: true, tca: false, vignetting: false })).toEqual(['colour fringing', 'vignetting'])
  })
})
