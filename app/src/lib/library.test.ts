import { describe, expect, it } from 'vitest'
import { correctionsLabel, errClass, fmtPx, parseSize, sourceOptions } from './library'

describe('library helpers', () => {
  it('grades fitting errors', () => {
    expect(errClass(0.18)).toBe('ok')
    expect(errClass(1.2)).toBe('warn')
    expect(errClass(9.4)).toBe('bad')
    expect(errClass(null)).toBe('')
    expect(fmtPx(0.001)).toBe('<0.01 px')
    expect(fmtPx(0.183)).toBe('0.18 px')
  })

  it('parses image sizes', () => {
    expect(parseSize('7864x5200')).toEqual([7864, 5200])
    expect(parseSize(' 7864 × 5200 ')).toEqual([7864, 5200])
    expect(parseSize('')).toBeNull()
    expect(parseSize('7864')).toBe('invalid')
  })

  it('offers sources that fit the picked files', () => {
    expect(sourceOptions(['/a/x.lcp'])).toEqual(['lcp'])
    expect(sourceOptions(['/a/Adobe LCP'])).toEqual(['lcp'])
    expect(sourceOptions(['/a/l.xml'])).toEqual(['xml'])
    expect(sourceOptions(['/a/x.lcp', '/a/l.xml'])).toEqual(['lcp', 'xml', 'both'])
  })

  it('labels corrections', () => {
    expect(correctionsLabel({ distortion: true, tca: false, vignetting: true })).toBe('distortion, vignetting')
    expect(correctionsLabel({ distortion: false, tca: false, vignetting: false })).toBe('none')
  })
})
