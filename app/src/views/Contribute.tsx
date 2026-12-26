import { useEffect, useRef, useState, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open, save } from '@tauri-apps/plugin-dialog'
import { openUrl } from '@tauri-apps/plugin-opener'
import {
  DRAFT_KEY,
  EMPTY,
  KIND_LABEL,
  LINKS,
  RAW,
  addPhotos,
  fileName,
  hasText,
  loadDraft,
  missing,
  num,
  request,
  size,
  type Check,
  type Draft,
  type Kind,
  type LensInfo,
  type Packaged,
  type Photo,
  type Shot,
} from '../lib/contribute'
import type { LibState } from '../lib/library'
import { Link } from './Library'
import { Commands } from './Setup'

const RAW_FILTER = [{ name: 'RAW photos', extensions: [...RAW, ...RAW.map((x) => x.toUpperCase())] }]
const KINDS: Kind[] = ['distortion', 'tca', 'vignetting']

const mm = (v: number[]) => v.map((x) => `${x}`).join(', ') + ' mm'
const stops = (v: number[]) => v.map((x) => `f/${x}`).join(', ')

/** What to shoot, per correction: the calibration service's own instructions. */
function howTo(kind: Kind, plan: Check['plan']): ReactNode {
  const zoom = plan.focals.length > 1
  if (kind === 'distortion')
    return (
      <ul>
        <li>
          Photograph a modern building with <b>long, perfectly straight lines</b>, from at least 5 m away. Brick and tiles aren't straight enough.
        </li>
        <li>
          One line must run the <b>full width</b>, almost touching the long edge of the frame. A second one belongs about a third of the way in.{' '}
          <Link href={LINKS.examples}>See good and bad examples</Link>.
        </li>
        <li>{zoom ? <>One photo at each of about <b>{mm(plan.focals)}</b>.</> : 'One photo is enough for a prime.'} Use around f/8, the lowest ISO and a tripod.</li>
      </ul>
    )
  if (kind === 'tca')
    return (
      <ul>
        <li>
          Photograph <b>sharp, high-contrast edges</b> right into the corners, such as dark windows with white frames, from at least 8 m away.
        </li>
        <li>{zoom ? 'Use the same focal lengths as for distortion.' : 'One photo is enough for a prime.'} Use around f/8, the lowest ISO and a tripod.</li>
      </ul>
    )
  return (
    <ul>
      <li>
        Hold a <b>plain white diffuser</b> flat against the lens: opal acrylic or milk glass, up to 3 mm thick. Point the camera at an evenly lit ceiling or a cloudy sky, never at a screen.
      </li>
      <li>
        Focus manually at <b>infinity</b>, use the lowest ISO, and make it bright without overexposing.
      </li>
      <li>
        {zoom ? <>At each of about <b>{mm(plan.focals)}</b>, take</> : 'Take'} one photo at each of <b>{stops(plan.apertures)}</b>.
      </li>
    </ul>
  )
}

function Value(props: { exif: number | null; typed: number | null; unit: string; label: string; guess?: number | null; onChange: (v: number | null) => void }) {
  const [text, setText] = useState(props.typed ? String(props.typed) : '')
  if (props.exif !== null) return <>{props.unit === 'f/' ? `f/${props.exif}` : `${props.exif} mm`}</>
  return (
    <input
      className={`tiny ${props.typed ? '' : 'needed'}`}
      value={text}
      aria-label={props.label}
      placeholder={props.guess ? `f/${props.guess}?` : props.unit}
      title={props.guess ? `Your camera estimated f/${props.guess}, which can be a stop off. Enter the opening you set.` : undefined}
      onChange={(e) => {
        setText(e.target.value)
        props.onChange(num(e.target.value) || null)
      }}
    />
  )
}

export default function Contribute(props: { active: boolean }) {
  const [d, setD] = useState<Draft>(() => loadDraft(localStorage.getItem(DRAFT_KEY)))
  const [info, setInfo] = useState<LensInfo | null>(null)
  const [check, setCheck] = useState<Check | null>(null)
  const [names, setNames] = useState<string[]>([])
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<{ at: Kind | 'lens' | 'package'; text: string } | null>(null)
  const [done, setDone] = useState<Packaged | null>(null)
  const { active } = props

  const update = (p: Partial<Draft>) => {
    setD((o) => ({ ...o, ...p }))
    setDone(null)
  }
  useEffect(() => localStorage.setItem(DRAFT_KEY, JSON.stringify(d)), [d])
  useEffect(() => {
    if (!active) return
    invoke<LibState>('lib_state')
      .then((l) => setNames([...new Set(l.profiles.map((p) => p.model))].sort()))
      .catch(() => {})
  }, [active])

  // Look the lens up when the name settles; fill the range from the name
  // only where nothing was typed.
  const model = d.model.trim()
  const filledFor = useRef(model)
  useEffect(() => {
    if (!active) return
    let live = true
    const t = setTimeout(() => {
      if (!model) return setInfo(null)
      invoke<LensInfo>('contribute_lens', { model })
        .then((i) => {
          if (!live) return
          setInfo(i)
          const fresh = filledFor.current !== model
          filledFor.current = model
          setD((o) => ({
            ...o,
            focalMin: i.focal && (fresh || !o.focalMin) ? String(i.focal[0]) : o.focalMin,
            focalMax: i.focal && (fresh || !o.focalMin) ? (i.focal[1] > i.focal[0] ? String(i.focal[1]) : '') : o.focalMax,
            widest: i.widest && (fresh || !o.widest) ? String(i.widest) : o.widest,
          }))
        })
        .catch((e) => live && setError({ at: 'lens', text: String(e) }))
    }, 300)
    return () => {
      live = false
      clearTimeout(t)
    }
  }, [active, model])

  useEffect(() => {
    if (!active) return
    let live = true
    const t = setTimeout(() => {
      invoke<Check>('contribute_check', { request: request(d) })
        .then((c) => live && setCheck(c))
        .catch((e) => live && setError({ at: 'package', text: String(e) }))
    }, 150)
    return () => {
      live = false
      clearTimeout(t)
    }
  }, [active, d])

  const read = async (paths: string[], at: Kind | 'lens', then: (p: Photo[]) => void) => {
    setBusy('Reading the photos…')
    setError(null)
    try {
      then(await invoke<Photo[]>('contribute_photos', { paths }))
    } catch (e) {
      setError({ at, text: String(e) })
    } finally {
      setBusy(null)
    }
  }
  const pick = async (kind: Kind, folder: boolean) => {
    const r = await open(folder ? { directory: true, multiple: false } : { multiple: true, filters: RAW_FILTER })
    const paths = typeof r === 'string' ? [r] : (r ?? [])
    if (paths.length === 0) return
    await read(paths, kind, (photos) => {
      const named = photos.find((p) => p.lens)?.lens
      setD((o) => ({ ...o, model: o.model.trim() ? o.model : (named ?? ''), shots: addPhotos(o.shots, kind, photos) }))
      setDone(null)
    })
  }
  const fromPhoto = async () => {
    const r = await open({ multiple: false, filters: RAW_FILTER })
    if (typeof r !== 'string') return
    await read([r], 'lens', ([p]) => {
      if (p.lens) update({ model: p.lens })
      else setError({ at: 'lens', text: "This photo doesn't say which lens it was taken with. Type the name below." })
    })
  }
  const setShot = (s: Shot, p: Partial<Shot> | null) =>
    update({ shots: p ? d.shots.map((x) => (x === s ? { ...x, ...p } : x)) : d.shots.filter((x) => x !== s) })

  const pack = async () => {
    if (!check) return
    const dest = await save({ defaultPath: check.file_name, filters: [{ name: 'Package', extensions: ['tar.gz'] }] })
    if (!dest) return
    setBusy('Writing the package…')
    setError(null)
    try {
      setDone(await invoke<Packaged>('contribute_package', { request: request(d), dest: /\.tar\.gz$/i.test(dest) ? dest : `${dest}.tar.gz` }))
    } catch (e) {
      setError({ at: 'package', text: String(e) })
    } finally {
      setBusy(null)
    }
  }
  const clear = () => {
    if (window.confirm('Clear the lens and the photo lists? Your photo files are not touched.')) {
      setD(EMPTY)
      setInfo(null)
      setDone(null)
      setError(null)
    }
  }

  const field = (label: string, key: 'focalMin' | 'focalMax' | 'widest' | 'narrowest', placeholder: string) => (
    <label className="field">
      <span>{label}</span>
      <input value={d[key]} placeholder={placeholder} onChange={(e) => update({ [key]: e.target.value })} />
    </label>
  )
  const err = (at: Kind | 'lens' | 'package') => error?.at === at && <p className="bad">{error.text}</p>
  const planned = (check?.plan.focals.length ?? 0) > 0

  return (
    <div className="contribute">
      <h2 className="page-title">Contribute a lens to Lensfun</h2>
      <p className="intro">
        Lensfun is made by volunteers, from photographers' test shots. Take some RAW photos with your lens, and this page checks and packages them for you to upload.
        Lensfun's volunteers turn them into a profile for everyone. They don't accept profiles converted from Adobe's LCP files.
      </p>

      <section className="card">
        <h2>1. The lens</h2>
        <label className="field spaced">
          <span>Lens name, as the camera writes it</span>
          <div className="row">
            <input list="contribute-lenses" value={d.model} placeholder="Summilux-M 1:1.4/50 ASPH." onChange={(e) => update({ model: e.target.value })} />
            <button type="button" disabled={!!busy} onClick={fromPhoto}>
              Read from a photo…
            </button>
          </div>
        </label>
        <datalist id="contribute-lenses">
          {names.map((x) => (
            <option key={x} value={x} />
          ))}
        </datalist>
        <div className="lens-range">
          {field('Focal length (mm)', 'focalMin', '50')}
          {field('Long end, if a zoom (mm)', 'focalMax', 'prime')}
          {field('Largest opening (f/)', 'widest', '1.4')}
          {field('Smallest opening (f/)', 'narrowest', '16')}
        </div>
        {err('lens')}
        {info && model && <CoverageNote info={info} onUse={(m) => update({ model: m })} />}
      </section>

      <section className="card">
        <h2>2. The photos</h2>
        {!planned ? (
          <p className="muted">Fill in the lens first: what to shoot depends on it.</p>
        ) : (
          <>
            <p className="small">
              Do as many of the three as you can: one complete set is enough to send. Use <b>one camera</b> for all of them, shoot <b>RAW</b>, and switch off lens
              corrections, stabilisation and HDR in the camera. <Link href={LINKS.tutorial}>Full tutorial with pictures</Link>
            </p>
            {check!.problems.map((p) => (
              <p key={p} className="bad small">
                {p}
              </p>
            ))}
            {KINDS.map((k) => {
              const g = check!.groups.find((x) => x.kind === k)!
              const own = d.shots.filter((s) => s.kind === k)
              return (
                <div key={k} className="shot-group">
                  <h3>
                    {KIND_LABEL[k]}{' '}
                    {g.state !== 'empty' && <span className={`badge tone-${g.state === 'complete' ? 'ok' : 'warning'}`}>{g.state === 'complete' ? 'complete' : 'more needed'}</span>}
                  </h3>
                  {howTo(k, check!.plan)}
                  {k === 'tca' && (
                    <label className="check small">
                      <input type="checkbox" checked={d.reuse} onChange={(e) => update({ reuse: e.target.checked })} /> Use my distortion photos for this too (they have sharp edges
                      into the corners)
                    </label>
                  )}
                  <div className="actions">
                    <button disabled={!!busy} onClick={() => pick(k, false)}>
                      Add photos…
                    </button>
                    <button disabled={!!busy} onClick={() => pick(k, true)}>
                      Add a folder…
                    </button>
                    {own.length > 0 && (
                      <button className="link small" onClick={() => update({ shots: d.shots.filter((s) => s.kind !== k) })}>
                        Remove all
                      </button>
                    )}
                  </div>
                  {err(k)}
                  {g.todo.map((t) => (
                    <p key={t} className="warn small">
                      {t}
                    </p>
                  ))}
                  {g.tips.map((t) => (
                    <p key={t} className="muted small">
                      {t}
                    </p>
                  ))}
                  {own.length > 0 && (
                    <table className="cands shots">
                      <tbody>
                        {own.map((s) => (
                          <tr key={s.photo.path}>
                            <td title={s.photo.path}>{fileName(s.photo.path)}</td>
                            <td className="nowrap">
                              <Value exif={s.photo.focal} typed={s.focal} unit="mm" label={`Focal length of ${fileName(s.photo.path)}`} onChange={(v) => setShot(s, { focal: v })} />
                            </td>
                            <td className="nowrap">
                              <Value exif={s.photo.aperture} typed={s.aperture} unit="f/" guess={s.photo.aperture_guess} label={`Aperture of ${fileName(s.photo.path)}`} onChange={(v) => setShot(s, { aperture: v })} />
                            </td>
                            <td className="nowrap muted">{s.photo.iso ? `ISO ${s.photo.iso}` : ''}</td>
                            <td className="nowrap">
                              <button className="link small" aria-label={`Remove ${fileName(s.photo.path)}`} onClick={() => setShot(s, null)}>
                                Remove
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  )}
                </div>
              )
            })}
          </>
        )}
      </section>

      <section className="card">
        <h2>3. Package and upload</h2>
        <p className="small">
          Uploading is up to you: this app sends nothing. The service asks for your email address. By uploading, you let its maintainer keep the photos, use them for
          calibration, and share them anonymously with other open source projects. The resulting lens data is published under <Link href={LINKS.license}>CC BY-SA 3.0</Link>.
        </p>
        <p className="small">
          The photos are packaged unchanged, with their EXIF, such as the camera's serial number.
          {check && check.with_location > 0 && (
            <b className="warn">
              {' '}
              {check.with_location} of them record{check.with_location === 1 ? 's' : ''} where {check.with_location === 1 ? 'it was' : 'they were'} taken.
            </b>
          )}
        </p>
        <div className="actions">
          <button className={done ? '' : 'primary'} disabled={!check?.ready || !!busy} onClick={pack}>
            Save the package…
          </button>
          {busy ? (
            <span className="muted">{busy}</span>
          ) : check?.ready ? (
            <span className="muted">
              {check.files} photo{check.files === 1 ? '' : 's'}, {size(check.bytes)}, {check.camera}
            </span>
          ) : (
            <span className="muted">Available once one set of photos is complete.</span>
          )}
        </div>
        {err('package')}
        {done && check && (
          <div className="packaged">
            <p className="ok">
              ✓ Saved {done.files} photo{done.files === 1 ? '' : 's'} ({size(done.bytes)}) to <span className="file">{done.path}</span>
            </p>
            <ol>
              <li>
                <button className="primary small-btn" onClick={() => openUrl(LINKS.upload)}>
                  Open the upload page
                </button>{' '}
                and choose the package.
              </li>
              <li>
                Paste this into the comments. It will be public, in a GitHub issue:
                <Commands lines={check.comment.trim().split('\n')} />
              </li>
              <li>You get an email with a link to follow the progress. Volunteers do the work, so it can take a while.</li>
            </ol>
          </div>
        )}
      </section>
      {(d.model || d.shots.length > 0) && (
        <button className="link small" onClick={clear}>
          Start over with another lens
        </button>
      )}
    </div>
  )
}

function CoverageNote(props: { info: LensInfo; onUse: (m: string) => void }) {
  const { found, similar, database_date } = props.info.coverage
  const live = <Link href={LINKS.coverage}>Check Lensfun's current list</Link>
  const date = database_date ? ` (${new Date(database_date * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' })})` : ''
  if (found) {
    const m = missing(found)
    return m.length === 0 ? (
      <p className="small">
        <b className="ok">Lensfun already has this lens</b>, with all three corrections, so there's no need to send it.
      </p>
    ) : (
      <p className="small">
        <b>Lensfun has this lens, but only partly:</b> {hasText(found)}. Photos for {m.join(' and ')} would help. {live} first.
      </p>
    )
  }
  return (
    <div className="small">
      <p>
        <b>Not in the Lensfun database on this computer{date}.</b> It may have been added since: {live} before you start.
      </p>
      {similar.length > 0 && (
        <p className="muted">
          Similar names it does have:{' '}
          {similar.map((k, i) => (
            <span key={`${k.maker}${k.model}`}>
              {i > 0 && ', '}
              <button className="link" title={`Has ${hasText(k)}. Use this name`} onClick={() => props.onUse(k.model)}>
                {k.model}
              </button>
            </span>
          ))}
        </p>
      )}
    </div>
  )
}
