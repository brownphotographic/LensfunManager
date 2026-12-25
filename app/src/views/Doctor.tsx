import { useEffect, useRef, useState, type ReactNode } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open, save } from '@tauri-apps/plugin-dialog'
import { writeText } from '@tauri-apps/plugin-clipboard-manager'
import {
  exportContents,
  exportFileName,
  findingsFor,
  flavourLabel,
  readnessLabel,
  verdict,
  STATE_MARK,
  TAB_LABEL,
  type AppReport,
  type Finding,
  type Overview,
  type Report,
} from '../lib/report'

interface Inputs {
  xml: string
  image: string
  lens: string
  cameraMaker: string
  cameraModel: string
  scanFolder: string
  probe: boolean
}

const DEFAULTS: Inputs = { xml: '', image: '', lens: '', cameraMaker: '', cameraModel: '', scanFolder: '', probe: true }
const PHOTO_KEY = 'lfm.checkPhoto'

function PathField(props: {
  label: string
  value: string
  onChange: (v: string) => void
  pick: 'file' | 'dir'
  filters?: { name: string; extensions: string[] }[]
  placeholder?: string
}) {
  const browse = async () => {
    const r = await open({ directory: props.pick === 'dir', multiple: false, filters: props.filters })
    if (typeof r === 'string') props.onChange(r)
  }
  return (
    <label className="field">
      <span>{props.label}</span>
      <div className="row">
        <input value={props.value} placeholder={props.placeholder} onChange={(e) => props.onChange(e.target.value)} />
        <button type="button" onClick={browse}>
          Browse…
        </button>
      </div>
    </label>
  )
}

function FindingList({ items }: { items: Finding[] }) {
  if (!items.length) return null
  return (
    <ul className="findings">
      {items.map((f, i) => (
        <li key={i} className={`sev-${f.severity}`}>
          <div className="f-title">{f.title}</div>
          {f.detail && <div className="f-detail">{f.detail}</div>}
          {f.fix && <div className="f-fix">→ {f.fix}</div>}
        </li>
      ))}
    </ul>
  )
}

function AppCard({ a, findings }: { a: AppReport; findings: Finding[] }) {
  const v = verdict(a)
  const [open, setOpen] = useState(v.tone !== 'ok')
  const lib = a.install.lib
  return (
    <section className={`card tone-${v.tone}`}>
      <header onClick={() => setOpen(!open)}>
        <div>
          <h2>{a.label}</h2>
          <div className="sub">
            {flavourLabel(a.install.flavour)} · {a.install.location}
          </div>
        </div>
        <div className={`badge tone-${v.tone}`}>{v.text}</div>
      </header>
      {open && (
        <div className="card-body">
          <dl className="facts">
            <dt>Lensfun</dt>
            <dd>
              {lib ? `${lib.version ?? '0.3.x'} — ${lib.provenance}` : 'not found'}
              {a.build && ` · accepts DB format ≤ ${a.build.max_db}`}
            </dd>
            {a.install.db_setting && (
              <>
                <dt>DBDirectory</dt>
                <dd>
                  <code>{a.install.db_setting.value === '' ? '(empty)' : a.install.db_setting.value}</code> from {a.install.db_setting.source}
                </dd>
              </>
            )}
            <dt>Rule</dt>
            <dd className="muted">{a.install.rule_source}</dd>
          </dl>

          <h3>Directories</h3>
          <table className="sources">
            <tbody>
              {a.sources.map((s, i) => (
                <tr key={i} className={`r-${s.readness}`}>
                  <td className="rd">{readnessLabel(s.readness)}</td>
                  <td>
                    <div>
                      <code>{s.shown}</code> <span className="muted">{s.role}</span>
                      {!s.exists && <span className="muted"> (missing)</span>}
                      {s.exists && (
                        <span className="muted">
                          {' '}
                          · {s.file_count} xml · format {s.formats.join(',') || '–'}
                        </span>
                      )}
                    </div>
                    <div className="why">{s.why}</div>
                    {s.rejected_groups.map((g, i) => (
                      <div key={i} className="file bad">
                        {g.count} files rejected (e.g. {g.examples.join(', ')}): {g.reason}
                      </div>
                    ))}
                    {s.files.map((f) => (
                      <div key={f.name} className={`file ${f.is_target ? 'target' : ''} ${f.rejected ? 'bad' : ''}`}>
                        {f.is_target ? '▶ ' : ''}
                        {f.name}
                        {f.symlink_target && <span className="muted"> → {f.symlink_target}</span>} · v{f.db_version ?? '?'} · {f.lenses} lenses
                        {f.rejected && <div className="why bad">rejected: {f.rejected}</div>}
                      </div>
                    ))}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>

          {a.auto && (
            <>
              <h3>Auto-match from the photo's EXIF</h3>
              <dl className="facts">
                <dt>Camera</dt>
                <dd>
                  {a.auto.camera ? `${a.auto.camera.maker} ${a.auto.camera.model} [${a.auto.camera.mount}]` : <b className="bad">not found</b>}
                </dd>
                <dt>Lens query</dt>
                <dd>
                  <code>{a.auto.lens_query}</code>
                  <div className="muted small">{a.auto.attempts.join(' · ')}</div>
                </dd>
                <dt>Selected</dt>
                <dd>
                  {a.auto.selected ? (
                    <>
                      {a.auto.selected.maker} {a.auto.selected.model} <span className="muted">(score {a.auto.selected.score})</span>
                      {a.auto.selected_is_target && <b className="ok"> — your profile</b>}
                    </>
                  ) : (
                    <b className="bad">nothing</b>
                  )}
                </dd>
              </dl>
            </>
          )}
          {a.whatifs.length > 0 && (
            <>
              <h3>What-if (tested with this app's own Lensfun)</h3>
              <ul className="whatifs">
                {a.whatifs.map((w, i) => (
                  <li key={i} className={w.selected_is_target ? 'ok' : 'bad'}>
                    {w.selected_is_target ? '✓' : '✗'} {w.label}: {w.selected ? `selects “${w.selected.model}”` : 'no match'}
                  </li>
                ))}
              </ul>
            </>
          )}
          {a.probe?.error && <p className="bad">Probe failed: {a.probe.error}</p>}
          {a.probe_skipped && <p className="muted">Live probe skipped: {a.probe_skipped}</p>}

          <h3>Where the central library would install</h3>
          <p>
            {a.deploy.dir ? (
              <>
                <code>{a.deploy.dir}</code> · {a.deploy.method} · format {a.deploy.format}
              </>
            ) : (
              <b className="warn">No writable directory — {a.deploy.method}</b>
            )}
          </p>
          <p className="muted small">{a.deploy.note}</p>

          <h3>Findings</h3>
          <FindingList items={findings} />
        </div>
      )}
    </section>
  )
}

function ExportMenu({ report, text }: { report: Report; text: string }) {
  const [open, setOpen] = useState(false)
  const [status, setStatus] = useState<{ ok: boolean; msg: string } | null>(null)
  const done = (ok: boolean, msg: string) => {
    setOpen(false)
    setStatus({ ok, msg })
  }
  const copy = async () => {
    try {
      await writeText(text)
      done(true, `Copied the diagnosis (${text.split('\n').length} lines) to the clipboard`)
    } catch (e) {
      done(false, `Copy failed: ${e}`)
    }
  }
  const saveFile = async () => {
    setOpen(false)
    const path = await save({
      defaultPath: exportFileName(new Date()),
      filters: [
        { name: 'Text diagnosis', extensions: ['txt'] },
        { name: 'Full report (JSON)', extensions: ['json'] },
      ],
    })
    if (!path) return
    try {
      await invoke('save_export', { path, contents: exportContents(path, text, report) })
      done(true, `Saved to ${path}`)
    } catch (e) {
      done(false, String(e))
    }
  }
  return (
    <div className="export">
      <button onClick={() => setOpen(!open)} aria-expanded={open}>
        Export ▾
      </button>
      {open && (
        <div className="menu" role="menu">
          <button role="menuitem" onClick={copy}>
            Copy to clipboard
          </button>
          <button role="menuitem" onClick={saveFile}>
            Save to file…
          </button>
        </div>
      )}
      {status && <span className={`small ${status.ok ? 'ok' : 'bad'}`}>{status.msg}</span>}
    </div>
  )
}

export type GoTab = (tab: 'library' | 'install') => void

function OverviewCard(props: { o: Overview; onGo: GoTab; onLearn: (id: string) => void; busy: boolean; exportMenu: ReactNode; photo: string | null }) {
  const { o } = props
  const tone = o.status === 'ready' ? 'ok' : o.status === 'action' ? 'warn' : 'bad'
  return (
    <section className={`card overview tone-${tone}`}>
      <div className="summary-head">
        <h2 className="headline">
          {o.status === 'ready' ? '✓ ' : o.status === 'action' ? '→ ' : '✗ '}
          {o.headline}
        </h2>
        {props.exportMenu}
      </div>
      {props.photo && <div className="muted small">Checked with {props.photo}</div>}
      <ul className="applines">
        {o.apps.map((a) => (
          <li key={a.app} className={a.state}>
            <span className="mark">{STATE_MARK[a.state]}</span> <b>{a.app}</b> — {a.line}
          </li>
        ))}
      </ul>
      {o.steps.length > 0 && (
        <>
          <h3>What to do</h3>
          <ol className="steps">
            {o.steps.map((st, i) => (
              <li key={i}>
                <div>
                  <b>{st.title}</b>
                  {st.tab && (
                    <button className="primary small-btn" onClick={() => props.onGo(st.tab!)}>
                      Go to {TAB_LABEL[st.tab]} →
                    </button>
                  )}
                  {st.profile && (
                    <button className="primary small-btn" disabled={props.busy} onClick={() => props.onLearn(st.profile!)}>
                      Use this name
                    </button>
                  )}
                </div>
                <div className="muted">{st.detail}</div>
              </li>
            ))}
          </ol>
        </>
      )}
      {o.notes.map((n, i) => (
        <p key={i} className="muted small">
          ℹ {n}
        </p>
      ))}
    </section>
  )
}

export default function Doctor(props: { active: boolean; onGo: GoTab; onChanged: () => void }) {
  const [inp, setInp] = useState<Inputs>(() => ({ ...DEFAULTS, image: localStorage.getItem(PHOTO_KEY) ?? '' }))
  const inpRef = useRef(inp)
  useEffect(() => {
    inpRef.current = inp
    localStorage.setItem(PHOTO_KEY, inp.image)
  }, [inp])
  const [out, setOut] = useState<{ report: Report; text: string } | null>(null)
  const report = out?.report ?? null
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<string | null>(null)
  const set = (k: keyof Inputs) => (v: string | boolean) => setInp({ ...inp, [k]: v })

  // Check every time the tab is opened: the library or the install may
  // have changed since.
  useEffect(() => {
    if (!props.active) return
    let live = true
    invoke<{ report: Report; text: string }>('run_doctor', { args: inpRef.current })
      .then((r) => live && (setOut(r), setErr(null)))
      .catch((e) => live && setErr(String(e)))
    return () => {
      live = false
    }
  }, [props.active])

  const learn = async (id: string) => {
    const photo = out?.report.image?.file
    if (!photo) return
    setBusy(true)
    setErr(null)
    try {
      await invoke('lib_apply_learn', { id, photo })
      props.onChanged()
      setOut(await invoke<{ report: Report; text: string }>('run_doctor', { args: inp }))
    } catch (e) {
      setErr(String(e))
    } finally {
      setBusy(false)
    }
  }

  const run = async () => {
    setBusy(true)
    setErr(null)
    try {
      setOut(await invoke<{ report: Report; text: string }>('run_doctor', { args: inp }))
    } catch (e) {
      setErr(String(e))
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="doctor">
      <h2 className="page-title">③ Check</h2>
      <section className="inputs">
        <PathField
          label="A photo taken with the lens you want corrected"
          value={inp.image}
          onChange={set('image')}
          pick="file"
          filters={[{ name: 'RAW', extensions: ['dng', 'DNG', 'rwl', 'nef', 'cr2', 'cr3', 'arw', 'raf', 'orf', 'rw2', 'pef'] }]}
        />
        <p className="hint">
          The check tells you whether ART, RawTherapee and darktable each pick the right profile for this photo by themselves. It changes nothing. Without a photo it
          only checks that each app reads your library.
        </p>
        <div className="actions">
          <button className="primary" onClick={run} disabled={busy}>
            {busy ? 'Checking…' : out ? 'Check again' : 'Check'}
          </button>
        </div>
        <details>
          <summary>Advanced</summary>
          <PathField
            label="A specific Lensfun XML to check (default: your library)"
            value={inp.xml}
            onChange={set('xml')}
            pick="file"
            filters={[{ name: 'Lensfun XML', extensions: ['xml'] }]}
            placeholder="~/Documents/…/leica-lcps.xml"
          />
          <div className="row3">
            <label className="field">
              <span>Camera maker</span>
              <input value={inp.cameraMaker} onChange={(e) => set('cameraMaker')(e.target.value)} placeholder="Leica Camera AG" />
            </label>
            <label className="field">
              <span>Camera model</span>
              <input value={inp.cameraModel} onChange={(e) => set('cameraModel')(e.target.value)} placeholder="LEICA M10-R" />
            </label>
            <label className="field">
              <span>Lens (as the camera writes it)</span>
              <input value={inp.lens} onChange={(e) => set('lens')(e.target.value)} placeholder="Summilux-M 1:1.4/50 ASPH." />
            </label>
          </div>
          <PathField label="Scan a folder for the lens names your camera writes" value={inp.scanFolder} onChange={set('scanFolder')} pick="dir" />
          <label className="check">
            <input type="checkbox" checked={inp.probe} onChange={(e) => set('probe')(e.target.checked)} /> Live probe with each app's own Lensfun
          </label>
        </details>
      </section>

      {err && <p className="bad">{err}</p>}

      {!report && !err && <p className="hint">Checking your apps…</p>}
      {report && (
        <OverviewCard
          o={report.overview}
          onGo={props.onGo}
          onLearn={learn}
          busy={busy}
          photo={report.image ? `${report.image.make} ${report.image.model} · “${report.image.lens}”` : null}
          exportMenu={out && <ExportMenu report={out.report} text={out.text} />}
        />
      )}
      {report && (
        <details className="technical">
          <summary>Technical details: what each app reads and why (for troubleshooting)</summary>
          <section className="summary">
            <div className="summary-head">
              <h2>Diagnosis</h2>
            </div>
            <ul>
              {report.summary.map((s, i) => (
                <li key={i}>{s}</li>
              ))}
            </ul>
            {report.image && (
              <p className="muted">
                Photo: {report.image.make} {report.image.model} · lens <code>{report.image.lens || '(none)'}</code>
                {report.image.focal ? ` · ${report.image.focal} mm` : ''}
              </p>
            )}
            {report.xml && (
              <p className="muted">
                Profile{report.xml.auto_selected ? ' (picked automatically)' : ''}: {report.xml.shown} — format {report.xml.summary_version ?? '?'}, {report.xml.lenses} lenses, {report.xml.calib_models.join(', ')}
              </p>
            )}
            <FindingList items={findingsFor(report.findings, null)} />
          </section>
          {report.folder_scan.length > 0 && (
            <section className="card">
              <h2>Lens names found in the folder</h2>
              <table className="sources">
                <tbody>
                  {report.folder_scan.map(([id, n], i) => (
                    <tr key={i}>
                      <td className="rd">{n}×</td>
                      <td>
                        {id.make} {id.model} · <code>{id.lens || '(no lens)'}</code>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </section>
          )}
          {report.apps.map((a) => (
            <AppCard key={a.label + a.install.location} a={a} findings={findingsFor(report.findings, a.label)} />
          ))}
          <p className="muted small">
            Central library: {report.library.dir} {report.library.exists ? `(${report.library.profiles} profiles)` : '(not created yet)'}
          </p>
        </details>
      )}
    </div>
  )
}
