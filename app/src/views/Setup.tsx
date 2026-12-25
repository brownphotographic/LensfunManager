import { useCallback, useEffect, useState } from 'react'
import { invoke } from '@tauri-apps/api/core'
import { writeText } from '@tauri-apps/plugin-clipboard-manager'
import { FLATSEAL_URL, STATE_LABEL, needed, optionalMissing, verdict, type Access, type AccessItem } from '../lib/access'
import { Link } from './Library'

/** Setup & permissions: opens on first launch and from the top bar. */
export default function Setup(props: { onClose: () => void; onLoaded?: (a: Access) => void }) {
  const [a, setA] = useState<Access | null>(null)
  const [error, setError] = useState<string | null>(null)
  const { onLoaded, onClose } = props
  const load = useCallback(() => {
    invoke<Access>('access_check')
      .then((x) => {
        setA(x)
        onLoaded?.(x)
      })
      .catch((e) => setError(String(e)))
  }, [onLoaded])
  useEffect(load, [load])
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    window.addEventListener('keydown', k)
    return () => window.removeEventListener('keydown', k)
  }, [onClose])

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal" role="dialog" aria-label="Setup and permissions" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>Setup &amp; permissions</h2>
          <button className="link" onClick={onClose} aria-label="Close">
            ✕
          </button>
        </div>
        {error && <p className="warn">Couldn't check: {error}</p>}
        {!a && !error && <p className="busy">Checking which folders Lensfun Manager can reach…</p>}
        {a && <Body a={a} />}
        <div className="modal-foot">
          {a?.sandboxed && (
            <button
              onClick={() => {
                setA(null)
                load()
              }}
              title="Permissions you grant take effect when the app starts: reopen it first">
              Check again
            </button>
          )}
          <button className="primary" onClick={onClose}>
            {a && needed(a).length ? 'Close for now' : 'Done'}
          </button>
        </div>
      </div>
    </div>
  )
}

function Commands(props: { lines: string[] }) {
  const [copied, setCopied] = useState(false)
  const text = props.lines.join('\n')
  return (
    <div className="commands">
      <pre>{text}</pre>
      <button
        className="small"
        onClick={() =>
          writeText(text)
            .catch(() => navigator.clipboard.writeText(text))
            .then(() => setCopied(true))
        }
      >
        {copied ? 'Copied ✓' : 'Copy'}
      </button>
    </div>
  )
}

function FixSteps(props: { items: AccessItem[]; appId: string }) {
  const { items } = props
  return (
    <div className="fix">
      <div className="fix-way">
        <h3>With Flatseal (no terminal)</h3>
        <ol>
          <li>
            Install <Link href={FLATSEAL_URL}>Flatseal</Link> from Flathub (or GNOME Software) if you don't have it.
          </li>
          <li>Open Flatseal and pick <b>Lensfun Manager</b> on the left.</li>
          {items.map((i) => (
            <li key={i.grant}>
              {i.flatseal}
              <span className="muted small"> — {i.label.toLowerCase()}</span>
            </li>
          ))}
          <li>Close Lensfun Manager and open it again.</li>
        </ol>
      </div>
      <div className="fix-way">
        <h3>Or in a terminal</h3>
        <Commands lines={items.map((i) => i.command)} />
        <p className="muted small">Then close Lensfun Manager and open it again. These only change this app's permissions, for your user.</p>
      </div>
    </div>
  )
}

function Body(props: { a: Access }) {
  const { a } = props
  const v = verdict(a)
  const need = needed(a)
  const opt = optionalMissing(a)
  return (
    <>
      <div className={`card verdict tone-${v.tone === 'ok' ? 'ok' : 'warning'}`}>
        <h2>
          {v.tone === 'ok' ? '✓ ' : '⚠ '}
          {v.title}
        </h2>
        {need.length > 0 && (
          <p>
            Missing: {need.map((i) => i.label.toLowerCase()).join(', ')}.
          </p>
        )}
        <p className="next">{v.next}</p>
      </div>

      {need.length > 0 && <FixSteps items={need} appId={a.app_id} />}

      {a.sandboxed && (
        <details open={opt.length > 0 && need.length === 0}>
          <summary>Photos on other drives{opt.length ? ` (${opt.length} not reachable now)` : ''}</summary>
          <p className="small">
            Lensfun Manager reads photos to check which lens profile the apps pick. Photos in your home folder work as they are. For photos on a NAS share or another
            disk, give it read-only access to that folder:
          </p>
          {opt.length > 0 && <FixSteps items={opt} appId={a.app_id} />}
          <p className="small">Any other folder (replace the path):</p>
          <Commands lines={[`flatpak override --user --filesystem=/path/to/photos:ro ${a.app_id}`]} />
        </details>
      )}

      {a.sandboxed && (
        <details>
          <summary>Everything it checked ({a.items.filter((i) => i.state === 'ok').length} of {a.items.length} reachable)</summary>
          <table className="access-table">
            <tbody>
              {a.items.map((i) => (
                <tr key={i.label}>
                  <td className={i.state === 'ok' ? 'ok' : i.required ? 'warn' : 'muted'}>{i.state === 'ok' ? '✓' : i.required ? '✗' : '–'}</td>
                  <td>
                    <b>{i.label}</b>
                    {i.path && <code className="path">{i.path}</code>}
                    <div className="muted small">{i.why}</div>
                  </td>
                  <td className="nowrap small">
                    {STATE_LABEL[i.state]}
                    {!i.required && <div className="muted">optional</div>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </details>
      )}

      <InstallHelp a={a} />
    </>
  )
}

function InstallHelp(props: { a: Access }) {
  const id = props.a.app_id
  return (
    <details>
      <summary>Installing, updating and removing the Flatpak</summary>
      <ul className="small install-help">
        <li>
          <b>Install</b> the downloaded bundle (it fetches the GNOME runtime from Flathub if needed):
          <Commands lines={['flatpak install --user LensfunManager_*_x86_64.flatpak']} />
          Or double-click the <code>.flatpak</code> file to open it in GNOME Software.
        </li>
        <li>
          <b>Update:</b> install the new bundle the same way. Your profiles and settings stay: they live in your home folder, not inside the app.
        </li>
        <li>
          <b>Undo permission changes</b> you made:
          <Commands lines={[`flatpak override --user --reset ${id}`]} />
        </li>
        <li>
          <b>Uninstall:</b> first use ② Install → Advanced → Undo the install if you want the apps back as they were, then
          <Commands lines={[`flatpak uninstall --user ${id}`]} />
        </li>
        <li>
          <b>Command line:</b> <code>flatpak run --command=lensfun-manager {id} doctor</code>
        </li>
        <li>
          Lensfun Manager needs ART, RawTherapee or darktable installed. Each app reads lens profiles when it starts, so restart an app after installing profiles.
        </li>
      </ul>
    </details>
  )
}
