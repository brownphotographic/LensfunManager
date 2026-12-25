import { useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { errClass, fmtPx, type LibState } from '../lib/library'
import {
  ROW_CHOICES,
  ROW_STATE_LABEL,
  STATUS_CLASS,
  STATUS_LABEL,
  changes,
  confirmText,
  countChanges,
  countsText,
  plainSummary,
  ACCURACY_LABEL,
  CORRECTS_LABEL,
  FOCAL_LABEL,
  NO_FILTER,
  VIEW_LABEL,
  focalText,
  bulk,
  isSelected,
  makerShort,
  matches,
  rowChange,
  selectChoice,
  type ApplyResult,
  type Choice,
  type InstallOut,
  type Plan,
  type ProfileRow,
  type Accuracy,
  type Corrects,
  type Focal,
  type RowFilter,
  type RowState,
  type View,
} from '../lib/install'

function PlanView(props: { plan: Plan }) {
  return (
    <>
      {props.plan.actions.map((a, i) => (
        <div key={i} className="action">
          <span className={`badge ${STATUS_CLASS[a.status]}`}>{STATUS_LABEL[a.status]}</span> {a.summary}
          {a.apps.length > 0 && <div className="hint small">for {a.apps.join(', ')}</div>}
          {a.details.map((d, j) => (
            <div key={j} className="small sub">
              {d}
            </div>
          ))}
          {a.reason && <div className="bad small">{a.reason}</div>}
        </div>
      ))}
      {props.plan.notes.map((n, i) => (
        <p key={i} className="hint">
          {n}
        </p>
      ))}
      {props.plan.blockers.map((b, i) => (
        <p key={i} className="bad">
          {b}
        </p>
      ))}
    </>
  )
}

function ProfileChoices(props: { plan: Plan; choices: Record<string, Choice>; setChoices: (c: Record<string, Choice>) => void }) {
  const { plan, choices, setChoices } = props
  const rows = plan.profiles
  const [fl, setFl] = useState<RowFilter>(() => ({ ...NO_FILTER, view: rows.some((r) => r.state !== 'same') ? 'waiting' : 'all' }))
  const eff = (r: ProfileRow) => choices[r.id] ?? r.default
  const count = (v: View) => rows.filter((r) => matches(r, eff(r), { ...NO_FILTER, view: v })).length
  const ORDER: Record<RowState, number> = { changed: 0, new: 1, removed: 2, same: 3 }
  const shown = rows.filter((r) => matches(r, eff(r), fl)).sort((a, b) => ORDER[a.state] - ORDER[b.state] || a.model.localeCompare(b.model))
  const makers = [...new Set(rows.map((r) => r.maker))].sort()
  const mounts = [...new Set(rows.map((r) => r.mount).filter(Boolean))].sort()
  const selectedShown = shown.filter((r) => isSelected(r, eff(r))).length
  const narrowed = fl.view !== 'all' || !!fl.maker || !!fl.mount || !!fl.accuracy || !!fl.corrects || !!fl.focal || !!fl.text.trim()
  const sel = (label: string, value: string, set: (v: string) => void, opts: [string, string][]) => (
    <label className="field inline">
      <span>{label}</span>
      <select value={value} onChange={(e) => set(e.target.value)} className={value ? 'active' : ''}>
        <option value="">any</option>
        {opts.map(([v, l]) => (
          <option key={v} value={v}>
            {l}
          </option>
        ))}
      </select>
    </label>
  )
  if (rows.length === 0) return <p className="muted">You have no profiles yet: add some in step ①.</p>
  const views: View[] = ['all', 'waiting', 'new', 'same', 'changed', 'removed', 'builtin', 'selected', 'unselected']
  return (
    <div className="choices">
      <div className="search-row">
        <input
          className="search"
          type="search"
          value={fl.text}
          placeholder="Search lenses: type any words, e.g. summilux 50, 80-200, voigtlander nokton"
          onChange={(e) => setFl({ ...fl, text: e.target.value })}
          autoFocus
        />
      </div>
      <div className="row filter choose-bar">
        <label className="field inline">
          <span>Show</span>
          <select value={fl.view} onChange={(e) => setFl({ ...fl, view: e.target.value as View })} className={fl.view !== 'all' ? 'active' : ''}>
            {views
              .filter((v) => v === 'all' || v === fl.view || count(v) > 0)
              .map((v) => (
                <option key={v} value={v}>
                  {VIEW_LABEL[v]} ({count(v)})
                </option>
              ))}
          </select>
        </label>
        {makers.length > 1 && sel('Maker', fl.maker, (v) => setFl({ ...fl, maker: v }), makers.map((m) => [m, `${makerShort(m)} (${rows.filter((r) => r.maker === m).length})`]))}
        {mounts.length > 1 && sel('Mount', fl.mount, (v) => setFl({ ...fl, mount: v }), mounts.map((m) => [m, `${m} (${rows.filter((r) => r.mount === m).length})`]))}
        {sel('Focal length', fl.focal ?? '', (v) => setFl({ ...fl, focal: v as Focal }), Object.entries(FOCAL_LABEL))}
        {sel('Accuracy', fl.accuracy ?? '', (v) => setFl({ ...fl, accuracy: v as Accuracy }), Object.entries(ACCURACY_LABEL))}
        {sel('Corrects', fl.corrects ?? '', (v) => setFl({ ...fl, corrects: v as Corrects }), Object.entries(CORRECTS_LABEL))}
      </div>
      <div className="row bulk small">
        <span>
          <b>{narrowed ? `These ${shown.length}` : `All ${shown.length}`}</b> ({selectedShown} selected):{' '}
          <button className="link" disabled={shown.length === 0} onClick={() => setChoices(bulk(choices, shown, true))}>
            Select all
          </button>{' '}
          ·{' '}
          <button className="link" disabled={shown.length === 0} onClick={() => setChoices(bulk(choices, shown, false))}>
            Unselect all
          </button>
        </span>
        {narrowed && (
          <span>
            Everything ({rows.length}):{' '}
            <button className="link" onClick={() => setChoices(bulk(choices, rows, true))}>
              Select all
            </button>{' '}
            ·{' '}
            <button className="link" onClick={() => setChoices(bulk(choices, rows, false))}>
              Unselect all
            </button>
          </span>
        )}
        {Object.keys(choices).length > 0 && (
          <button className="link" onClick={() => setChoices({})} title="Add new (except lenses the apps have built-in profiles for), overwrite newer versions, keep installed, remove what left your profiles">
            Back to suggested
          </button>
        )}
        {narrowed && (
          <button className="link" onClick={() => setFl(NO_FILTER)}>
            Clear search and filters
          </button>
        )}
      </div>
      {shown.length === 0 ? (
        <p className="muted">No profiles match. {narrowed && 'Change the filters above.'}</p>
      ) : (
        <table className="cands choices-table">
          <thead>
            <tr>
              <th title="Selected = in the apps after Install" />
              <th>Lens (name the camera writes)</th>
              <th>Mount</th>
              <th>Focal</th>
              <th title="How far the converted correction can stray from Adobe's; under 0.5 px is invisible">Accuracy</th>
              <th title="D = distortion, F = colour fringing (TCA), V = vignetting">Corrects</th>
              <th>Status</th>
              <th>Do</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((r) => {
              const ch = eff(r)
              const change = rowChange(r.state, ch)
              return (
                <tr key={r.id} className={`${change ? `will-${change}` : ''} ${isSelected(r, ch) ? '' : 'unpicked'}`}>
                  <td>
                    <input type="checkbox" checked={isSelected(r, ch)} title="In the apps after Install" onChange={(e) => setChoices({ ...choices, [r.id]: selectChoice(r, e.target.checked) })} />
                  </td>
                  <td>
                    {r.model}
                    {r.replaces_builtin && (
                      <div className="hint" title={r.replaces_builtin}>
                        {ch === 'nothing' ? 'the apps keep their built-in profile for this lens' : "replaces the apps' built-in profile for this lens"}
                      </div>
                    )}
                  </td>
                  <td>{r.mount}</td>
                  <td className="nowrap">{focalText(r)}</td>
                  <td className={errClass(r.worst_px)}>{fmtPx(r.worst_px)}</td>
                  <td className="corrects">
                    <span className={r.distortion ? 'on' : 'off'} title="distortion">D</span>
                    <span className={r.tca ? 'on' : 'off'} title="colour fringing (TCA)">F</span>
                    <span className={r.vignetting ? 'on' : 'off'} title="vignetting">V</span>
                  </td>
                  <td className={`state-${r.state}`}>{ROW_STATE_LABEL[r.state]}</td>
                  <td>
                    <select value={ch} onChange={(e) => setChoices({ ...choices, [r.id]: e.target.value as Choice })}>
                      {ROW_CHOICES[r.state].map((o) => (
                        <option key={o.value} value={o.value}>
                          {o.label}
                        </option>
                      ))}
                    </select>
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      )}
    </div>
  )
}

export default function Install(props: { active: boolean; onGo: (t: 'library' | 'check') => void; onChanged: () => void }) {
  const [plans, setPlans] = useState<InstallOut | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [result, setResult] = useState<ApplyResult | null>(null)
  const [lib, setLib] = useState<LibState | null>(null)
  const [choices, setChoices] = useState<Record<string, Choice>>({})
  const { onChanged } = props

  const refresh = async () => {
    setBusy('Working out what is needed…')
    setError(null)
    try {
      setPlans(await invoke<InstallOut>('install_plan'))
    } catch (e) {
      setError(String(e))
      setPlans(null)
    } finally {
      setBusy(null)
    }
  }
  // Re-plan whenever the tab is opened: the library or ART may have changed.
  useEffect(() => {
    if (!props.active) return
    let live = true
    invoke<LibState>('lib_state').then((l) => live && setLib(l))
    invoke<InstallOut>('install_plan')
      .then((p) => {
        if (!live) return
        setPlans(p)
        setError(null)
        // Planning may have rebuilt the library's lens data: refresh the step bar.
        onChanged()
      })
      .catch((e) => live && (setError(String(e)), setPlans(null)))
    return () => {
      live = false
    }
  }, [props.active, onChanged])

  const apply = async (p: Plan) => {
    if (!window.confirm(confirmText(p, choices))) return
    setBusy(p.uninstall ? 'Undoing…' : 'Installing…')
    setError(null)
    try {
      setResult(await invoke<ApplyResult>('install_apply', { uninstall: p.uninstall, fingerprint: p.fingerprint, choices: p.uninstall ? null : choices }))
      setChoices({})
    } catch (e) {
      setError(String(e))
    } finally {
      setBusy(null)
    }
    await refresh()
    props.onChanged()
  }
  const moveStorage = async () => {
    if (lib && lib.profiles.length > 0 && !window.confirm(`Your ${lib.profiles.length} profile(s) stay in the current folder and won't appear in the new one. Continue?`)) return
    const r = await open({ directory: true, multiple: false, title: 'Folder for Lensfun Manager’s converted profiles' })
    if (typeof r !== 'string') return
    try {
      setLib(await invoke<LibState>('lib_choose', { dir: r }))
      props.onChanged()
      await refresh()
    } catch (e) {
      setError(String(e))
    }
  }
  const inst = plans?.install
  const c = inst ? countChanges(inst, choices) : { add: 0, overwrite: 0, remove: 0, setup: 0, total: 0 }
  const selectedAfter = (inst?.profiles ?? []).filter((r) => isSelected(r, choices[r.id] ?? r.default)).length
  const keptBuiltin = (inst?.profiles ?? []).filter((r) => r.replaces_builtin && r.state === 'new' && (choices[r.id] ?? r.default) === 'nothing').length
  const skipped = (inst?.profiles ?? []).filter((r) => r.state === 'new' && (choices[r.id] ?? r.default) === 'nothing').length

  const installed = !!plans?.uninstall.installed
  const lines = inst ? plainSummary(inst) : []
  return (
    <div className="library">
      <h2 className="page-title">② Install</h2>
      <p className="intro">Puts the profiles from step ① into ART, RawTherapee and darktable. Nothing in the apps changes until you press Install.</p>
      {busy && <p className="hint">{busy}</p>}
      {!plans && !error && !busy && <section className="card"><p>Looking at your apps to work out what's needed… (a few seconds)</p></section>}
      {error?.startsWith('No profiles yet') ? (
        <section className="card next">
          <span>There's nothing to install yet: add your lens profiles first.</span>
          <button className="primary" onClick={() => props.onGo('library')}>
            Go to ① Profiles →
          </button>
        </section>
      ) : (
        error && <p className="bad">{error}</p>
      )}
      {inst && (
        <section className="card">
          {c.total === 0 && inst.installed && skipped > 0 ? (
            <div className="installed-head">
              <div className="big-ok">✓ Nothing to install with these choices.</div>
              <p>
                You're skipping {skipped} new profile{skipped > 1 ? 's' : ''}: {skipped > 1 ? 'they stay' : 'it stays'} in step ① but not in the apps. Choose Add on a row to install it.
              </p>
            </div>
          ) : c.total === 0 && inst.installed ? (
            <div className="installed-head">
              <div className="big-ok">✓ Installed. Nothing waiting.</div>
              <p>
                {inst.installed_at ? `Last installed ${new Date(inst.installed_at * 1000).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })}. ` : ''}
                When you add or change profiles in step ①, they wait here until you press Install.
              </p>
            </div>
          ) : (
            <div className="install-head">
              <div>
                <div className="big-todo">{inst.installed ? 'Changes waiting to install' : 'Ready to install'}</div>
                <p>
                  {countsText(c) ? <>Profiles: <b>{countsText(c)}</b>. </> : null}
                  {keptBuiltin > 0 && (
                    <>
                      {keptBuiltin} lens{keptBuiltin > 1 ? 'es' : ''} the apps already have built-in profiles for {keptBuiltin > 1 ? 'are' : 'is'} skipped, so the built-in ones stay (Show “Replacing built-ins” to change that).{' '}
                    </>
                  )}
                  {selectedAfter === 0 && <b className="warn">No profiles selected: the apps will only have their built-in ones. </b>}
                  {c.setup > 0 && !inst.installed && 'Sets up ART, RawTherapee and darktable to read them. '}
                  {c.setup > 0 && inst.installed && `${c.setup} app setting${c.setup > 1 ? 's' : ''} to update. `}
                  Change any row below before installing.
                </p>
              </div>
              <button className="primary big" disabled={!!busy || inst.blockers.length > 0} onClick={() => apply(inst)}>
                {busy === 'Installing…' ? 'Installing…' : inst.installed ? `Install ${c.total} change${c.total > 1 ? 's' : ''}` : 'Install'}
              </button>
            </div>
          )}
          {inst.blockers.map((b, i) => (
            <p key={i} className="bad">
              {b}
            </p>
          ))}
          <ProfileChoices plan={inst} choices={choices} setChoices={setChoices} />
          <ul className="plain apps-lines">
            {lines.map((l) => (
              <li key={l.apps} className={l.blocked ? 'bad' : l.done ? 'ok' : ''}>
                <span className="mark">{l.blocked ? '✗' : l.done ? '✓' : '•'}</span>
                <span>
                  <b>{l.apps}</b>: {l.done ? 'set up to read your installed profiles.' : l.what}
                  {l.blocked && <div className="bad small">Can't: {l.blocked}</div>}
                </span>
              </li>
            ))}
          </ul>
          {c.total === 0 && (
            <div className="actions">
              <button className="primary big" onClick={() => props.onGo('check')}>
                Next: ③ Check with a photo →
              </button>
            </div>
          )}
          <p className="muted small">If an app is open while you install, restart it afterwards: apps read lenses when they start. To remove everything, see Advanced below.</p>
          <details className="spaced">
            <summary className="small">Show the exact file changes</summary>
            <PlanView plan={inst} />
          </details>
        </section>
      )}

      {result && result.skipped.length > 0 && (
        <section className="card">
          {result.skipped.map((d, i) => (
            <div key={i} className="warn small">
              skipped: {d}
            </div>
          ))}
        </section>
      )}

      {(plans || error) && (<details className="advanced">
        <summary>Advanced</summary>
        {lib && (
          <section className="card">
            <h3>Lensfun Manager's working folder</h3>
            <p className="small">
              <span className="file">{lib.dir}</span>
            </p>
            <p className="hint">
              Your profiles from step ① are already stored here, and the apps read them from here once installed. You don't need to change it. Move it only if you want
              it somewhere that's backed up.
            </p>
            <button disabled={!!busy} onClick={moveStorage}>
              Use a different folder…
            </button>
          </section>
        )}
        {installed && plans && (
          <section className="card">
            <h3>Undo the install</h3>
            <PlanView plan={plans.uninstall} />
            <div className="actions">
              <button disabled={!!busy || changes(plans.uninstall).length === 0 || plans.uninstall.blockers.length > 0} onClick={() => apply(plans.uninstall)}>
                Undo…
              </button>
            </div>
          </section>
        )}
      </details>)}
    </div>
  )
}
