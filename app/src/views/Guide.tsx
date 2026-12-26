import type { ReactNode } from 'react'
import { REPO_URL } from '../lib/about'
import { LINKS } from '../lib/contribute'
import { Link } from './Library'
import Modal from './Modal'

/** Help → User guide. Same content as the README's “Using it” and “Contribute a lens to Lensfun”: keep them in step. */
const SECTIONS: { id: string; title: string; body: ReactNode }[] = [
  {
    id: 'start',
    title: 'Quick start',
    body: (
      <>
        <p>
          The switch at the top chooses what you're doing: <b>Import</b> puts lens profiles into your photo apps, and <b>Contribute</b> sends photos of a lens to the
          Lensfun project. These are the steps in Import.
        </p>
        <p>You need ART, RawTherapee or darktable installed, and lens profiles to add (Adobe's LCP files, or Lensfun XML).</p>
        <ol>
          <li>
            In <b>① Profiles</b>, add the profiles for your lenses.
          </li>
          <li>
            In <b>② Install</b>, close ART, then press <b>Install</b>.
          </li>
          <li>Restart any photo app that was open: apps read lens profiles when they start.</li>
          <li>
            In <b>③ Check</b>, choose a photo to confirm that each app picks the right profile.
          </li>
        </ol>
        <p>Nothing in your photo apps changes until you press Install.</p>
      </>
    ),
  },
  {
    id: 'profiles',
    title: '① Profiles: build your library',
    body: (
      <>
        <ul>
          <li>
            <b>Adobe Camera Raw or DNG Converter in Bottles or Wine:</b> their profiles are found automatically. Pick a maker and press <b>Convert</b>.
          </li>
          <li>
            <b>Your own files:</b> use <b>Choose a folder of LCP profiles…</b> or <b>Choose profile files…</b>
          </li>
          <li>
            <b>No profiles yet?</b> Open <b>Don't have any LCP profiles?</b> in step ① for how to get Adobe's for free.
          </li>
        </ul>
        <p>You see a preview before anything is added. For each lens it shows:</p>
        <ul>
          <li>
            <b>Accuracy:</b> the furthest the converted correction strays from Adobe's, in pixels. Under 0.5 px can't be seen.
          </li>
          <li>
            <b>What it corrects:</b> distortion, colour fringing and vignetting.
          </li>
        </ul>
        <p>Profiles with a large error or no lens mount start unticked, so you can decide.</p>
      </>
    ),
  },
  {
    id: 'install',
    title: '② Install: put them in your apps',
    body: (
      <>
        <p>The list shows every profile and what Install will do with it: add, overwrite, keep or remove. Change any row first if you like.</p>
        <ul>
          <li>
            <b>Search:</b> type any words in any order, such as <code>summilux 50</code> or <code>80-200</code>. The filters narrow the list further.
          </li>
          <li>
            <b>Select all</b> and <b>Unselect all</b> act on the rows shown.
          </li>
          <li>
            <b>Built-in profiles stay by default.</b> If your apps already have a profile for a lens, yours starts unticked. To use yours, choose{' '}
            <b>Show → Replacing built-ins</b> and tick it. Built-in profiles are never deleted, only hidden while yours is installed.
          </li>
        </ul>
        <p>
          <b>Close ART before installing:</b> it rewrites its settings file when it closes.
        </p>
      </>
    ),
  },
  {
    id: 'check',
    title: '③ Check: confirm with a photo',
    body: (
      <>
        <p>
          Choose a photo taken with the lens and press <b>Check</b>. For each app you see which profile it will pick by itself, and whether it's yours. The check
          changes nothing.
        </p>
        <p>
          If a profile isn't picked, the result says why and what to do. When only the name is wrong, press <b>Use this name</b> to give the profile the exact name your
          camera writes, then install again.
        </p>
      </>
    ),
  },
  {
    id: 'undo',
    title: 'Undoing an install',
    body: (
      <p>
        Open <b>② Install → Advanced → Undo the install</b> and press <b>Undo…</b> This removes what Install created and puts ART's setting back. Your library stays, so
        you can install again later.
      </p>
    ),
  },
  {
    id: 'contribute',
    title: 'Contribute: send a lens to Lensfun',
    body: (
      <>
        <p>
          If Lensfun doesn't have your lens, or lacks some corrections for it, its volunteers can make a profile from your RAW photos. They don't accept data from
          Adobe's LCP files, so profiles from Import can't be sent.
        </p>
        <ol>
          <li>
            Switch to <b>Contribute</b> and type the lens name, or press <b>Read from a photo…</b> Check the focal length and openings, because they decide which photos
            you need. You also see what the Lensfun database on your computer has for this lens.
          </li>
          <li>
            Take the photos (see below) and add them to each set. The app shows what's still missing. Your lists are kept if you close it, so you can take several days.
          </li>
          <li>
            Press <b>Save the package…</b>, then <b>Open the upload page</b> and choose the package there. The service asks for your email address.
          </li>
          <li>Paste the text the app gives you into the comments. You then get an email with a link to follow the progress.</li>
        </ol>
      </>
    ),
  },
  {
    id: 'shooting',
    title: 'Contribute: taking the photos',
    body: (
      <>
        <p>
          One complete set is enough, but all three make a better profile. Use one camera, RAW and the lowest normal ISO. Switch off lens corrections, stabilisation and
          HDR.
        </p>
        <ul>
          <li>
            <b>Distortion:</b> a modern building with perfectly straight lines, from at least 5 m away, at around f/8. One line runs the full width, almost touching the
            long edge of the frame; another sits about a third of the way in. <Link href={LINKS.examples}>Good and bad examples</Link>
          </li>
          <li>
            <b>Colour fringing:</b> sharp, high-contrast edges into the corners, from at least 8 m away, at around f/8. Your distortion photos can serve for this too.
          </li>
          <li>
            <b>Vignetting:</b> an evenly lit ceiling or cloudy sky, through a white diffuser held flat against the lens, focused at infinity. Take five openings: fully
            open, the next three stops, and the smallest.
          </li>
          <li>
            <b>Zooms:</b> repeat each set at five or more focal lengths, including both ends.
          </li>
        </ul>
        <p>
          <b>Missing values:</b> if the camera didn't record a focal length or aperture, type it into the marked box. Leica M cameras only estimate the aperture, and
          Lensfun ignores the estimate, so note down the opening you set. Your photo files aren't changed.
        </p>
        <p>
          The app can't judge the picture itself: check sharpness and straight lines yourself. <Link href={LINKS.tutorial}>Full tutorial with pictures</Link>
        </p>
      </>
    ),
  },
  {
    id: 'privacy',
    title: 'Contribute: before you upload',
    body: (
      <ul>
        <li>The app sends nothing itself. Only you can upload the package.</li>
        <li>The photos keep their EXIF, including the camera's serial number and any location. The app warns you if some record a location.</li>
        <li>
          The service's maintainer may keep the photos and share them anonymously with other open source projects. The lens data is published under{' '}
          <Link href={LINKS.license}>CC BY-SA 3.0</Link>. Your comments become public on GitHub.
        </li>
      </ul>
    ),
  },
  {
    id: 'trouble',
    title: 'Troubleshooting',
    body: (
      <ul>
        <li>
          <b>A profile isn't picked:</b> run ③ Check with a photo from that lens. Usually the name or the mount doesn't match what the camera writes, or the profile is
          unticked in ② because the app has its own.
        </li>
        <li>
          <b>ART doesn't show the profile:</b> close ART completely, install again, then start ART.
        </li>
        <li>
          <b>A folder or photo can't be reached (Flatpak):</b> open <b>Setup → Setup &amp; permissions</b>. It shows what's missing and how to fix it. Reopen Lensfun
          Manager afterwards.
        </li>
        <li>
          <b>“exiv2 is not installed” or “unsquashfs is not installed”:</b> install <code>exiv2</code> or <code>squashfs-tools</code> with your system's package manager.
        </li>
        <li>
          <b>Contribute says photos were taken with another lens:</b> press <b>Read from a photo…</b> so the name matches exactly.
        </li>
        <li>
          <b>Save the package… stays grey:</b> at least one set must be complete, and every message in red solved.
        </li>
        <li>
          <b>Asking for help:</b> in ③ Check, use <b>Export → Copy to clipboard</b> and paste the report into a <Link href={`${REPO_URL}/issues`}>GitHub issue</Link>. It
          includes folder paths from your computer, so read it first.
        </li>
      </ul>
    ),
  },
  {
    id: 'more',
    title: 'More information',
    body: (
      <p>
        The <Link href={`${REPO_URL}#readme`}>project page</Link> covers the command line, Flatpak permissions, and exactly what the app changes on your computer.
      </p>
    ),
  },
]

export default function Guide(props: { onClose: () => void }) {
  return (
    <Modal title="User guide" className="guide" onClose={props.onClose}>
      <nav className="guide-toc" aria-label="Contents">
        {SECTIONS.map((s) => (
          <button key={s.id} className="link" onClick={() => document.getElementById(`guide-${s.id}`)?.scrollIntoView({ block: 'start' })}>
            {s.title}
          </button>
        ))}
      </nav>
      {SECTIONS.map((s) => (
        <section key={s.id} id={`guide-${s.id}`}>
          <h3>{s.title}</h3>
          {s.body}
        </section>
      ))}
    </Modal>
  )
}
