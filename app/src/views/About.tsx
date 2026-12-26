import { useEffect, useState } from 'react'
import { getVersion } from '@tauri-apps/api/app'
import licenseText from '../../../LICENSE?raw'
import { APP_NAME, AUTHOR, LICENSE_NAME, REPO_URL } from '../lib/about'
import { Link } from './Library'
import Modal from './Modal'

export default function About(props: { onClose: () => void; onLicense: () => void }) {
  const [version, setVersion] = useState('…')
  useEffect(() => {
    getVersion()
      .then(setVersion)
      .catch(() => setVersion('unknown'))
  }, [])
  return (
    <Modal title={`About ${APP_NAME}`} className="about" onClose={props.onClose}>
      <div className="about-head">
        <img src="/favicon.svg" alt="" width={64} height={64} />
        <div>
          <div className="about-name">{APP_NAME}</div>
          <div className="muted">Version {version}</div>
        </div>
      </div>
      <p>
        Makes your own lens profiles work in ART, RawTherapee and darktable on Linux, and has each app pick the right profile automatically from the lens name your
        camera writes into every photo.
      </p>
      <p>
        It converts Adobe LCP profiles to the Lensfun format, keeps your profiles in one library, installs them where each app reads them, and checks with a real
        photo which profile each app will pick. It can also check and package your calibration photos to contribute a lens to Lensfun.
      </p>
      <dl className="facts">
        <dt>Author</dt>
        <dd>{AUTHOR}</dd>
        <dt>Project</dt>
        <dd>
          <Link href={REPO_URL}>{REPO_URL.replace('https://', '')}</Link>
        </dd>
        <dt>License</dt>
        <dd>
          {LICENSE_NAME}{' '}
          <button className="link" onClick={props.onLicense}>
            Read it
          </button>
        </dd>
      </dl>
      <p className="muted small">
        © 2026 {AUTHOR}. This program comes with absolutely no warranty. It is free software, and you are welcome to redistribute it under the terms of its license.
      </p>
    </Modal>
  )
}

export function License(props: { onClose: () => void }) {
  return (
    <Modal title="License" onClose={props.onClose}>
      <p>
        {APP_NAME} is free software: you can redistribute it and/or modify it under the terms of the {LICENSE_NAME}.
      </p>
      <pre className="license-text" tabIndex={0}>
        {licenseText}
      </pre>
    </Modal>
  )
}
