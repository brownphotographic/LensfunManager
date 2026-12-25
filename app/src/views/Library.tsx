import { Fragment, useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { openUrl } from '@tauri-apps/plugin-opener'
import {
  LINKS,
  MOUNTS,
  errClass,
  fmtPx,
  parseSize,
  sourceOptions,
  type AdobeFound,
  type AdobeSource,
  type Candidate,
  type Corrections,
  type LibState,
  type Profile,
  type SourceChoice,
} from '../lib/library'

const ALL: Corrections = { distortion: true, tca: true, vignetting: true }
const SOURCE_LABEL: Record<SourceChoice, string> = {
  lcp: 'Adobe LCP',
  xml: 'Lensfun XML (v2 acm)',
  both: 'LCP, compared with the XML',
}

function useRun() {
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const run = async <T,>(label: string, f: () => Promise<T>): Promise<T | undefined> => {
    setBusy(label)
    setError(null)
    try {
      return await f()
    } catch (e) {
      setError(String(e))
      return undefined
    } finally {
      setBusy(null)
    }
  }
  return { busy, error, run }
}

const MISSING_KEY: Record<keyof Corrections, string> = { distortion: 'distortion', tca: 'tca', vignetting: 'vignetting' }

function CorrectionBoxes(props: { value: Corrections; onChange: (c: Corrections) => void; missing?: string[] }) {
  const box = (k: keyof Corrections, label: string) => {
    const absent = props.missing?.includes(MISSING_KEY[k]) ?? false
    return (
      <label className={`check ${absent ? 'absent' : ''}`} title={absent ? 'This LCP has no data for it' : undefined}>
        <input type="checkbox" disabled={absent} checked={!absent && props.value[k]} onChange={(e) => props.onChange({ ...props.value, [k]: e.target.checked })} />
        {label}
        {absent && <span className="absent-note">(not in this LCP)</span>}
      </label>
    )
  }
  return (
    <div className="boxes">
      {box('distortion', 'Distortion')}
      {box('tca', 'Colour fringing (TCA)')}
      {box('vignetting', 'Vignetting')}
    </div>
  )
}

function MountInput(props: { value: string; onChange: (v: string) => void; id: string }) {
  return (
    <>
      <input list={`mounts-${props.id}`} value={props.value} placeholder="mount" size={9} onChange={(e) => props.onChange(e.target.value)} />
      <datalist id={`mounts-${props.id}`}>
        {MOUNTS.map((m) => (
          <option key={m} value={m} />
        ))}
      </datalist>
    </>
  )
}

/** Ticked by default: accurate, and named and mounted (Lensfun drops a lens without a mount). */
function defaultPick(c: Candidate): boolean {
  return (c.summary.worst_px === null || c.summary.worst_px < 2) && c.mount.trim() !== '' && c.model.trim() !== ''
}

type Row = Candidate & { pick: boolean; open: boolean }

function leftOutReason(c: Row): string | null {
  if (!c.model.trim()) return 'no name'
  if (!c.mount.trim()) return 'no mount'
  if (c.summary.worst_px !== null && c.summary.worst_px >= 2) return 'converts poorly'
  return null
}

export function Link(props: { href: string; children: React.ReactNode }) {
  return (
    <a
      href={props.href}
      onClick={(e) => {
        e.preventDefault()
        openUrl(props.href).catch(() => window.open(props.href, '_blank'))
      }}
    >
      {props.children}
    </a>
  )
}

function GetProfilesHelp(props: { open: boolean; onLookAgain: () => void }) {
  return (
    <details className="help" open={props.open}>
      <summary>Don't have any LCP profiles?</summary>
      <p>
        Adobe's lens profiles (thousands of lenses, all makers) come free with <b>Adobe DNG Converter</b>, which Adobe only makes for Windows and macOS. On Linux:
      </p>
      <ol>
        <li>
          Download the Windows version from <Link href={LINKS.dngConverter}>Adobe's DNG Converter page</Link>.
        </li>
        <li>
          Install it with <b>Bottles</b> (from Flathub) or Wine. <Link href={LINKS.rawpedia}>RawPedia has step-by-step Wine instructions</Link>.
        </li>
        <li>
          Come back here and press <button className="link" onClick={props.onLookAgain}>Look again</button>: Lensfun Manager finds the profiles by itself. You don't need to run the
          converter.
        </li>
      </ol>
    </details>
  )
}

function AdobeOffer(props: { found: AdobeFound; busy: boolean; onConvert: (paths: string[], what: string) => void; onLookAgain: () => void }) {
  const { found } = props
  const [si, setSi] = useState(0)
  const src: AdobeSource = found.sources[Math.min(si, found.sources.length - 1)]
  const [picked, setPicked] = useState<string[]>(() => found.suggested.filter((n) => src.makers.some((m) => m.name === n)))
  const chosen = src.makers.filter((m) => picked.includes(m.name))
  const total = chosen.reduce((n, m) => n + m.count, 0)
  const rest = src.makers.filter((m) => !picked.includes(m.name))
  return (
    <div className="adobe">
      <div className="adobe-head">
        <b>Adobe's lens profiles are already on this computer</b>{' '}
        <span className="muted">
          ({src.count.toLocaleString()} profiles in {src.label}
          {src.also_in.length > 0 && `, also in ${src.also_in.join(', ')}`})
        </span>
        {found.sources.length > 1 && (
          <select
            value={si}
            onChange={(e) => {
              setSi(Number(e.target.value))
              setPicked([])
            }}
          >
            {found.sources.map((s, i) => (
              <option key={s.dir} value={i}>
                {s.label} ({s.count})
              </option>
            ))}
          </select>
        )}
      </div>
      <div className="row makers">
        <span>Which makers?</span>
        {chosen.map((m) => (
          <span key={m.name} className="chip">
            {m.name} <span className="muted">{m.count}</span>
            <button className="link" title="Remove" onClick={() => setPicked(picked.filter((x) => x !== m.name))}>
              ×
            </button>
          </span>
        ))}
        {rest.length > 0 && (
          <select
            value=""
            onChange={(e) => e.target.value && setPicked([...picked, e.target.value])}
            aria-label="Add a maker"
          >
            <option value="">{chosen.length ? '+ add another maker…' : 'choose a maker…'}</option>
            {rest.map((m) => (
              <option key={m.name} value={m.name}>
                {m.name} ({m.count})
              </option>
            ))}
          </select>
        )}
      </div>
      <div className="actions">
        <button
          className="primary"
          disabled={props.busy || chosen.length === 0}
          onClick={() => props.onConvert(chosen.flatMap((m) => m.paths), `${total} ${chosen.map((m) => m.name).join(' + ')} profiles from ${src.label}`)}
        >
          {chosen.length ? `Convert ${total} ${chosen.map((m) => m.name).join(' + ')} profile${total === 1 ? '' : 's'}` : 'Convert'}
        </button>
        <button className="link" onClick={props.onLookAgain}>
          Look again
        </button>
      </div>
    </div>
  )
}

function Import(props: { onAdded: (s: LibState) => void; onCancel?: () => void }) {
  const [paths, setPaths] = useState<string[]>([])
  const [source, setSource] = useState<SourceChoice>('lcp')
  const [corr, setCorr] = useState<Corrections>(ALL)
  const [size, setSize] = useState('')
  const [cands, setCands] = useState<Row[] | null>(null)
  const [errs, setErrs] = useState<string[]>([])
  const [filter, setFilter] = useState('')
  const [onlyOut, setOnlyOut] = useState(false)
  const [found, setFound] = useState<AdobeFound | null>(null)
  const [looks, setLooks] = useState(0)
  const [what, setWhat] = useState('')
  const { busy, error, run } = useRun()
  useEffect(() => {
    invoke<AdobeFound>('lib_adobe', { photo: localStorage.getItem('lfm.checkPhoto') || null })
      .then(setFound)
      .catch(() => setFound({ sources: [], suggested: [] }))
  }, [looks])
  const lookAgain = () => {
    setFound(null)
    setLooks((n) => n + 1)
  }
  const opts = sourceOptions(paths)
  const src = opts.includes(source) ? source : (opts[0] ?? 'lcp')
  const sz = parseSize(size)

  const preview = (ps: string[], what?: string) =>
    run(`Reading and converting ${what ?? `the profiles in ${ps.length === 1 ? ps[0] : `${ps.length} places`}`}…`, () =>
      invoke<{ candidates: Candidate[]; errors: string[] }>('lib_preview', {
        args: { paths: ps, source: opts.includes(source) ? source : (sourceOptions(ps)[0] ?? 'lcp'), corrections: corr, size: sz === 'invalid' ? null : sz },
      }),
    ).then((r) => {
      if (!r) return
      setErrs(r.errors)
      setCands(r.candidates.map((c) => ({ ...c, pick: defaultPick(c), open: false })))
    })
  const addPaths = async (dir: boolean, filters?: { name: string; extensions: string[] }[]) => {
    const r = await open({ directory: dir, multiple: true, filters })
    const list = Array.isArray(r) ? r : typeof r === 'string' ? [r] : []
    if (!list.length) return
    const ps = [...paths, ...list.filter((x) => !paths.includes(x))]
    setPaths(ps)
    setWhat('')
    await preview(ps)
  }
  const reset = () => {
    setPaths([])
    setCands(null)
    setErrs([])
  }
  const edit = (c: Row, patch: Partial<Row>) => setCands((cs) => cs && cs.map((x) => (x === c ? { ...x, ...patch } : x)))
  const picked = cands?.filter((c) => c.pick) ?? []
  const noMount = picked.filter((c) => !c.mount.trim())
  const noName = picked.filter((c) => !c.model.trim())
  const out = cands?.filter((c) => !c.pick) ?? []
  const reasons = out.reduce<Record<string, number>>((m, c) => {
    const r = leftOutReason(c) ?? 'unticked by you'
    m[r] = (m[r] ?? 0) + 1
    return m
  }, {})
  const untickIncomplete = () => setCands((cs) => cs && cs.map((c) => (c.pick && (!c.mount.trim() || !c.model.trim()) ? { ...c, pick: false } : c)))
  const canAdd = !busy && picked.length > 0 && noMount.length === 0 && noName.length === 0
  const add = () =>
    run('Adding…', () => invoke<LibState>('lib_add', { candidates: picked.map(({ pick: _p, open: _o, ...c }) => c) })).then((s) => {
      if (!s) return
      props.onAdded(s)
      reset()
    })
  const f = filter.trim().toLowerCase()
  const shown = (cands ?? []).filter((c) => (!onlyOut || !c.pick) && (!f || `${c.name} ${c.model}`.toLowerCase().includes(f)))
  const addButton = (
    <button className="primary big" disabled={!canAdd} onClick={add}>
      Add {picked.length} to your profiles
    </button>
  )

  return (
    <section className="card">
      {!cands && found === null && <p className="hint">Looking for Adobe lens profiles on this computer…</p>}
      {!cands && found && found.sources.length > 0 && (
        <AdobeOffer
          key={looks}
          found={found}
          busy={!!busy}
          onLookAgain={lookAgain}
          onConvert={(ps, w) => {
            setPaths(ps)
            setWhat(w)
            preview(ps, w)
          }}
        />
      )}
      {!cands && (
        <>
          {found && found.sources.length > 0 && <p className="or">Or choose LCP files from somewhere else:</p>}
          <div className="actions">
            <button className={found?.sources.length ? '' : 'primary'} disabled={!!busy} onClick={() => addPaths(true)}>
              Choose a folder of LCP profiles…
            </button>
            <button className={found?.sources.length ? '' : 'primary'} disabled={!!busy} onClick={() => addPaths(false, [{ name: 'Adobe LCP or Lensfun XML', extensions: ['lcp', 'xml'] }])}>
              Choose profile files…
            </button>
            {props.onCancel && (
              <button className="link" onClick={props.onCancel}>
                Cancel
              </button>
            )}
          </div>
          {found && <GetProfilesHelp key={looks} open={found.sources.length === 0} onLookAgain={lookAgain} />}
        </>
      )}
      {busy && <p className="busy">{busy}</p>}
      {error && <p className="bad">{error}</p>}
      {errs.map((e, i) => (
        <p key={i} className="warn small">
          Couldn't read: {e}
        </p>
      ))}
      {cands && cands.length === 0 && (
        <p>
          No LCP profiles found there. <button className="link" onClick={reset}>Choose again</button>
        </p>
      )}
      {cands && cands.length > 0 && (
        <>
          <div className="result-head">
            <div>
              <div>
                Found <b>{cands.length}</b> lens{cands.length > 1 ? 'es' : ''} in {what ? what : <span className="file">{paths.length === 1 ? paths[0] : `${paths.length} places`}</span>}.
              </div>
              <div className="small">
                <b className="ok">{picked.length} ticked</b>
                {out.length > 0 && (
                  <>
                    {' · '}
                    <button className="link" onClick={() => setOnlyOut(!onlyOut)}>
                      {out.length} left out
                    </button>{' '}
                    ({Object.entries(reasons).map(([r, n]) => `${n} ${r}`).join(', ')}): tick any you want anyway.
                  </>
                )}
              </div>
            </div>
            <div className="actions">
              {addButton}
              <button className="link" onClick={reset}>
                Start over
              </button>
            </div>
          </div>
          {(noMount.length > 0 || noName.length > 0) && (
            <div className="card blocker">
              <p>
                <b className="bad">Can't add yet:</b> {[...new Set([...noMount, ...noName])].map((c) => c.name).join(', ')}{' '}
                {noName.length ? 'need a name and a mount' : 'need a mount'} (type it in the red field), or leave them out.
              </p>
              <button onClick={untickIncomplete}>Leave them out</button>
            </div>
          )}
          <div className="row filter">
            <input type="search" className="search" value={filter} placeholder="Search your profiles: any words, e.g. summilux 50" onChange={(e) => setFilter(e.target.value)} />
            <label className="check small">
              <input type="checkbox" checked={onlyOut} onChange={(e) => setOnlyOut(e.target.checked)} /> only the ones left out
            </label>
          </div>
          <p className="hint">
            <b>Name the camera writes</b>: what the apps match on; for coded M lenses it's already right. <b>Accuracy</b>: how far the converted correction can stray
            from Adobe's, in pixels; under 0.5 px is invisible.
          </p>
          <table className="cands">
            <thead>
              <tr>
                <th />
                <th>Lens</th>
                <th>Name the camera writes</th>
                <th>Mount</th>
                <th>Accuracy</th>
              </tr>
            </thead>
            <tbody>
              {shown.map((c, i) => (
                <Fragment key={`${c.source_file}|${i}`}>
                  <tr className={c.pick ? '' : 'unpicked'}>
                    <td>
                      <input type="checkbox" checked={c.pick} onChange={(e) => edit(c, { pick: e.target.checked })} />
                    </td>
                    <td>
                      <button className="link" onClick={() => edit(c, { open: !c.open })} title="Details">
                        {c.open ? '▾' : '▸'} {c.name}
                      </button>
                      {c.duplicate_of && <div className="hint">updates the one you already have</div>}
                      {!c.pick && leftOutReason(c) && <div className="hint">left out: {leftOutReason(c)}</div>}
                    </td>
                    <td>
                      <input className={`name ${c.pick && !c.model.trim() ? 'missing' : ''}`} value={c.model} placeholder="required" onChange={(e) => edit(c, { model: e.target.value })} />
                    </td>
                    <td className={c.pick && !c.mount.trim() ? 'missing' : ''}>
                      <MountInput id={`c${i}`} value={c.mount} onChange={(v) => edit(c, { mount: v, mount_guessed: false })} />
                    </td>
                    <td className={errClass(c.summary.worst_px)}>{fmtPx(c.summary.worst_px)}</td>
                  </tr>
                  {c.open && (
                    <tr>
                      <td />
                      <td colSpan={4}>
                        <div className="row small">
                          <label className="field">
                            <span>Maker</span>
                            <input value={c.maker} size={20} onChange={(e) => edit(c, { maker: e.target.value })} />
                          </label>
                          <span className="hint">
                            Contains: {[c.summary.focals && 'distortion', c.summary.tca && 'colour fringing', c.summary.vignetting && 'vignetting'].filter(Boolean).join(', ') || 'nothing usable'}
                            {c.mount_guessed && ' · mount guessed from the name'}
                          </span>
                        </div>
                        <pre className="report">{c.report}</pre>
                      </td>
                    </tr>
                  )}
                </Fragment>
              ))}
            </tbody>
          </table>
          {shown.length > 10 && <div className="actions">{addButton}</div>}
          <details className="advanced">
            <summary className="small">Options</summary>
            <div className="inputs">
              {opts.length > 1 && (
                <label className="field">
                  <span>Convert from</span>
                  <select value={src} onChange={(e) => setSource(e.target.value as SourceChoice)}>
                    {opts.map((o) => (
                      <option key={o} value={o}>
                        {SOURCE_LABEL[o]}
                      </option>
                    ))}
                  </select>
                </label>
              )}
              <label className="field">
                <span>Corrections to include</span>
                <CorrectionBoxes value={corr} onChange={setCorr} />
              </label>
              <label className="field">
                <span>Image size the accuracy is measured at</span>
                <input value={size} placeholder="default: the profile's own, else 6000x4000. An M10-R is 7864x5200" onChange={(e) => setSize(e.target.value)} />
                {sz === 'invalid' && <span className="bad">Write it as width x height, e.g. 7864x5200</span>}
              </label>
              <button disabled={!!busy || sz === 'invalid'} onClick={() => preview(paths)}>
                Convert again with these options
              </button>
            </div>
          </details>
        </>
      )}
    </section>
  )
}

function ProfileRow(props: { p: Profile; onState: (s: LibState) => void }) {
  const { p } = props
  const [name, setName] = useState(p.model)
  const [mount, setMount] = useState(p.mount)
  const [open, setOpen] = useState(false)
  const { busy, error, run } = useRun()
  const update = (args: Record<string, unknown>) => run('Saving…', () => invoke<LibState>('lib_update', { args: { id: p.id, ...args } })).then((s) => s && props.onState(s))
  const remove = () => {
    if (!window.confirm(`Remove "${p.model}" from your profiles? (Your original LCP file isn't touched.)`)) return
    run('Removing…', () => invoke<LibState>('lib_remove', { id: p.id })).then((s) => s && props.onState(s))
  }
  const dirty = name !== p.model || mount !== p.mount
  const problem = p.summary.errors.length > 0
  return (
    <>
      <tr className={problem ? 'problem' : ''}>
        <td>
          <button className="link" onClick={() => setOpen(!open)} title="Details">
            {open ? '▾' : '▸'}
          </button>
        </td>
        <td>
          <input className="name" value={name} onChange={(e) => setName(e.target.value)} title="The name the camera writes into the photo: what the apps match on" />
          {p.learned.length > 0 && <div className="small ok">✓ matches your photo</div>}
          {problem && <div className="small bad">Not usable: {p.summary.errors[0]}</div>}
        </td>
        <td>
          <MountInput id={p.id} value={mount} onChange={setMount} />
        </td>
        <td className={errClass(p.summary.worst_px)}>{fmtPx(p.summary.worst_px)}</td>
        <td className="row-actions">
          {dirty && (
            <button disabled={!!busy} onClick={() => update({ model: name !== p.model ? name : undefined, mount: mount !== p.mount ? mount : undefined })}>
              Save
            </button>
          )}
          <button className="link" onClick={remove} disabled={!!busy}>
            Remove
          </button>
        </td>
      </tr>
      {(open || error) && (
        <tr className="details-row">
          <td />
          <td colSpan={4}>
            {error && <div className="bad small">{error}</div>}
            {open && (
              <div className="small">
                <CorrectionBoxes value={p.corrections} missing={p.summary.missing} onChange={(c) => update({ corrections: c })} />
                {p.other_names.length > 0 && <div>Also matches: {p.other_names.join(' · ')}</div>}
                <div className="muted">
                  {p.summary.models.join('/') || 'no distortion'} · {p.summary.focals} focal length{p.summary.focals === 1 ? '' : 's'} · crop {p.crop} · mount{' '}
                  {p.mount_confirmed ? 'confirmed from a photo' : 'guessed from the name'} · from {p.source.kind.toUpperCase()}
                </div>
                {p.learned.map((l, i) => (
                  <div key={i} className="ok">
                    ✓ "{l.exif_name}" confirmed from {l.camera} photo {l.photo.split('/').pop()}
                  </div>
                ))}
              </div>
            )}
          </td>
        </tr>
      )}
    </>
  )
}

function ProfileTable(props: { profiles: Profile[]; onState: (s: LibState) => void }) {
  const [filter, setFilter] = useState('')
  const f = filter.trim().toLowerCase()
  const words = f.split(/\s+/).filter(Boolean)
  const shown = props.profiles.filter((p) => words.every((w) => `${p.model} ${p.other_names.join(' ')} ${p.maker} ${p.mount}`.toLowerCase().includes(w)))
  return (
    <>
      {props.profiles.length > 8 && (
        <div className="row filter">
          <input value={filter} placeholder="Find a lens…" onChange={(e) => setFilter(e.target.value)} />
          {f && <span className="small muted">{shown.length} shown</span>}
        </div>
      )}
      <table className="cands profiles">
        <thead>
          <tr>
            <th />
            <th>Name the camera writes</th>
            <th>Mount</th>
            <th>Accuracy</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {shown.map((p) => (
            // Re-keyed on name/mount so the edit fields reset when the profile changes.
            <ProfileRow key={`${p.id}|${p.model}|${p.mount}`} p={p} onState={props.onState} />
          ))}
        </tbody>
      </table>
    </>
  )
}

export default function Library(props: { installed: boolean; pending: number; onGo: (t: 'install' | 'check') => void; onChanged: () => void }) {
  const [state, setStateRaw] = useState<LibState | null>(null)
  const { onChanged } = props
  const setState = (s: LibState) => {
    setStateRaw(s)
    onChanged()
  }
  const { error, run } = useRun()
  useEffect(() => {
    run('Loading…', () => invoke<LibState>('lib_state')).then((s) => s && setStateRaw(s))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  const [adding, setAdding] = useState(false)
  if (!state) return <p className={error ? 'bad' : 'hint'}>{error ?? 'Loading…'}</p>
  const n = state.profiles.length
  return (
    <div className="library">
      <h2 className="page-title">① Profiles</h2>
      <p className="intro">Add the Adobe LCP profiles for your lenses. Each one is converted so ART, RawTherapee and darktable can use it.</p>
      {state.error && <p className="bad">{state.error}</p>}
      {error && <p className="bad">{error}</p>}
      {n > 0 && (
        <section className="card next">
          {props.installed && props.pending > 0 ? (
            <>
              <span>
                <b>{props.pending}</b> change{props.pending > 1 ? 's' : ''} waiting to install. The apps don't see {props.pending > 1 ? 'them' : 'it'} until you install.
              </span>
              <button className="primary" onClick={() => props.onGo('install')}>
                Next: ② Install →
              </button>
            </>
          ) : props.installed ? (
            <>
              <span>
                All <b>{n}</b> profile{n > 1 ? 's are' : ' is'} installed in your apps.
              </span>
              <button className="primary" onClick={() => props.onGo('check')}>
                ③ Check with a photo →
              </button>
            </>
          ) : (
            <>
              <span>
                You have <b>{n}</b> profile{n > 1 ? 's' : ''}. The apps don't see them until they're installed.
              </span>
              <button className="primary" onClick={() => props.onGo('install')}>
                Next: ② Install →
              </button>
            </>
          )}
        </section>
      )}
      {n > 0 && (
        <section>
          <h3>Your profiles ({n})</h3>
          <ProfileTable profiles={state.profiles} onState={setState} />
        </section>
      )}
      {n === 0 || adding ? (
          <Import
            onAdded={(s) => {
              setState(s)
              setAdding(false)
            }}
            onCancel={n > 0 ? () => setAdding(false) : undefined}
          />
        ) : (
          <button onClick={() => setAdding(true)}>+ Add more profiles…</button>
        )}
    </div>
  )
}
