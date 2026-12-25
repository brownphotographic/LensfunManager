# Plan: Milestone 2 (steps 2 + 4): library, format-1 profiles, install, verify

Status: approved; **Phases A–D built (2026-12-24)**. Phase D has not been applied to the real system yet; Phase E (render check) is next. Results are in the README sections "Adobe LCP vs Lensfun coordinates" and "Rendering through each app's CLI".

## What Phase A changed in this plan
- **Use ÷35 when an LCP has no FocalLengthX.** That is how ART and RT apply LCPs, measured to 0.04 px. Lensfun's acm (÷36) is 2.8 % off in radius, so the "v2/acm XML" source is rescaled by 36/35 before fitting, and "both, compared" reports the difference.
- ART's `DBDirectory` must be an **absolute** path (relative values are reset on ART upgrades), and install must **refuse while ART is running** (it rewrites options on exit).
- No two files in a merged folder may define the same maker + model + crop factor: Lensfun replaces one with the other in directory order. The build step checks for this.
- The render test works on a tagged TIFF in all three CLIs, including EXIF auto-match. Phase E can use a synthetic grid, with no copy of any photo needed.
- The stock DB already names Leica M lenses in the camera's style ("Elmarit-M 1:2.8/28 Asph."), which supports learning names from photos.

## Goal and definition of done
Your Summilux-M 50 profile is **auto-selected from the DNG's EXIF** in ART 1.26.12,
RawTherapee 5.13 and darktable 5.6.1, with no manual pick.

Proof, on `20261129_09-36-47.DNG`:
1. The doctor reports `=> Summilux-M 1:1.4/50 ASPH. ✓ yours` for all four installs. This is the real result, not a what-if.
2. A fit report shows how closely the format-1 profile reproduces the Adobe correction, in pixels at the M10-R's resolution.
3. A render test, through the app you pick, agrees with that report.

## Decisions already made (from your answers)
| Topic | Decision |
|---|---|
| Library folder | Default `~/.local/share/lensfun-manager/library`; chosen at first launch, changeable later |
| ART | Merged folder (stock DB + your profiles); `DBDirectory` points at it; backup and confirmation first |
| Lens names | Learned from a sample photo per lens |
| Fit source | Per import: Adobe LCP, Lensfun v2/acm XML, or both compared |
| Corrections | Distortion, TCA and vignetting; you tick which ones go in the profile |
| Verification | You choose the app (ART, RawTherapee or darktable) |

## What is already verified (read against source this session)
- **Lensfun 0.3.4 coordinates** (`libs/lensfun/modifier.cpp:160-250`). Distortion and TCA use Hugin coordinates: r = 1 is half the *shorter* side of the calibration sensor. Vignetting `pa` uses r = 1 at the corner. ptlens maps undistorted to distorted (`mod-coord.cpp`).
- **Lensfun master `acm`** (`mod-coord.cpp:759-780`, `modifier.cpp:79`). r is in units of the *focal length*: NormScale = hypot(36,24)/crop / hypot(W,H) / RealFocal. Its formula is k1·r² + k2·r⁴ + k3·r⁶ plus tangential k4/k5. The code itself carries a FixMe saying it does not know whether Adobe means the nominal or the real focal length.
- Converting acm to ptlens is therefore a radius rescale: r_pt = r_acm · f / h, where h = hypot(36,24)/crop/hypot(aspect,1)/2. For the M10-R that is 12 mm, so for 50 mm r_pt = r_acm · 50/12. The image corner is at r_pt = 1.80.
  - ptlens r_d = r_u(a r³ + b r² + c r + 1−a−b−c) is **linear** in a, b, c, so the fit is an exact least-squares solve with no iteration.
  - Vignetting is easier still: Adobe's 1 + a1 r² + a2 r⁴ + a3 r⁶ maps to Lensfun `pa` with k_i = a_i · s^(2i). That is an exact conversion, not a fit.
- **Your Summilux LCP** (`Adobe LCP/Lens/Leica Camera AG (Leica SUMMILUX-M 50 mm f1.4 ASPH.) - RAW.lcp`) has a single PerspectiveModel entry: RadialDistortParam1–3, SensorFormatFactor 1, no FocalLengthX/ImageXCenter, no TCA and no vignetting data. **This lens can only get distortion correction**, whichever boxes you tick. Other LCPs in your folder (111 files) may have more.
- `lensfun-convert-lcp` copies the LCP's k's straight into acm and ignores FocalLengthX. Our converter is Rust, so the Python 3.14 forkserver hang does not apply.
- ART and RawTherapee processing profiles have `LcMode` (none / Lensfun auto / Lensfun manual / LCP file) and `LCPFile` (`ART procparams.cc:2022-2095`, `RT procparams.cc:2311-2358`). Both honour `ART_SETTINGS` / `RT_SETTINGS` for a separate config dir (`ART options.cc:2773`, `RT options.cc:2889`), so the render test never touches your settings.
- darktable's lens module stores `camera[128]`, `lens[128]`, `modify_flags` and `method` in its params (`DT lens.cc:122-150`, introspection v10). It has no LCP mode.

## Phase A: remaining read-only checks (no code)
1. **Adobe Camera Model spec**: the defaults when FocalLengthX/Y and ImageX/YCenter are absent, and whether r is normalised by focal length in units of max(W,H). This is cross-checked against ART's own LCP code (`rtengine/lcp.cc`), which is the reference behaviour we have to match.
2. Lensfun 0.3.4 formulas for `poly3`/`poly5` distortion, TCA `poly3`/`linear` and vignetting `pa`, with their exact coordinate systems.
3. Lensfun 0.3.4 `LoadDirectory`: flat or recursive, and the order when two files define the same lens.
4. Whether ART rewrites `~/.config/ART/options` on exit. If it does, editing it while ART runs would be undone, so the install refuses while ART is running.
5. CLI render paths: whether `ART-cli`, `rawtherapee-cli` and `darktable-cli` apply lens correction to a TIFF carrying EXIF Make/Model/Lens/FocalLength, or need a raw file. The fallback is a scratch *copy* of a sample DNG with the grid as the subject.

Checkpoint: a short findings note, with README updates.

## Phase B: fit engine (`lfm-core::fit`, CLI first) - DONE
Result, at M10-R resolution: the Summilux-M 50 converts with a worst error of 0.18 px (poly5), against a correction of up to 19.8 px. Across the 110 LCPs, 89 are under 0.5 px, 6 are 0.5-1 px, 9 are 1-2 px and 6 are above 2 px; the Summaron-M 28 is worst at 9.4 px. The emitted file loads in all four installs' Lensfun, and the what-if auto-selects it from the DNG.
Beyond the plan: a free uniform zoom in the fit (about halves the worst errors); LCP `AlternateLensNames` used as the EXIF name; the APEX and FocalLengthX problems in lensfun-convert-lcp (README).
Original plan:
- Parsers for **LCP** (all entries: focal, aperture, distance, PerspectiveModel, ChromaticRed/Blue, VignetteModel) and **v2 XML** (acm entries, from the existing `xmlinspect`).
- Per focal: convert the radius exactly, then fit **ptlens**, **poly5** and **poly3**. Pick the lowest residual, or let you choose. Report RMS and max error in pixels at the camera's resolution, plus where the max occurs (centre, edge or corner).
- TCA: fit `poly3` per channel from Adobe's red/blue scale and k's. Vignetting: exact `pa` per focal × aperture × distance.
- "Both, compared" mode: fit from LCP and from XML, report each residual, and flag lenses where the two sources differ by more than 0.1 px (a sign of converter error).
- Unsupported cases are reported, not guessed: fisheye LCPs, and tangential terms (k4/k5) above a threshold, since Lensfun 0.3.4 has none.
- CLI: `lensfun-manager fit <file.lcp|file.xml> [--source lcp|xml|both] [--corrections dist,tca,vign] [--json]`.
- Tests: synthetic curves with known answers (exact recovery), plus a radius-rescale test against hand-computed values.

Checkpoint: the fit table for the Summilux and all lenses in your folder.

## Phase C: central library (writes only inside the library folder) - DONE
Result on this machine, in a scratch library: Summilux-M 50 and Elmarit-M 28 were imported; the Summilux's name and mount were confirmed from the DNG; `check` shows all four installs load the build and auto-select the Summilux from the photo.
Beyond the plan: a `library` CLI; stock name-clash detection (replace vs compete). The maker now defaults to the LCP's Make ("Leica Camera AG", as in the stock DB); "Leica" made a competing duplicate of the stock Elmarit-M 28.
For Phase D: in ART's merged folder, leave out stock entries that a profile replaces (directory order is undefined there).
Original plan:
- **First run**: a dialog to choose the library folder (default above). The choice is stored in `~/.config/lensfun-manager/config.json`.
- Layout:
  ```
  library/
    manifest.json        # profiles, sources, EXIF names, chosen corrections, deployments + hashes
    sources/             # imported originals (copied, never modified)
    build/v1/lensfun-manager.xml   # generated format 1 (Lensfun 0.3.x)
    build/v2/lensfun-manager.xml   # generated format 2 (Lensfun ≥0.3.95)
  ```
- **Import**: LCP files or folders, or Lensfun XML. Pick the source, tick the corrections, and see the fit report before accepting.
- **Learn from photo**: drop a DNG. The app reads its EXIF (Make/Model/LensModel/focal) and proposes the matching profile (by focal length and name similarity), which you confirm. That sets the primary `<model>` to the EXIF name and takes the mount and crop factor from the camera match (M10-R → Leica M, crop 1).
- **Validation before anything is deployed**: each generated file is loaded by every detected app's own liblensfun (the existing probe), and the sample photo must auto-match. This covers the useful part of step 3.
- GUI: a **Library** tab (profiles, per-app status chips, import wizard with the fit chart, learn-from-photo drop zone).

## Phase D: install - BUILT
Dry run on this machine: 3 changes, nothing written (ART options checksum unchanged).
1. Create `~/.local/share/lensfun-manager/art-db` from `<art1.26.7.appimage>/share/lensfun` (56 files, the newest timestamp found). The stock Elmarit-M 28 is left out because ours replaces it.
2. Set `DBDirectory` in `~/.config/ART/options` from `share/lensfun` to the absolute art-db path.
3. Link `~/.local/share/lensfun/lensfun-manager.xml` for RawTherapee and darktable.

Full apply, verify and uninstall in a throwaway HOME, with copies of the options files and the real app libraries: all four installs auto-select "Summilux-M 1:1.4/50 ASPH." through their real lookup; re-planning finds nothing to do; uninstall restores the options file byte for byte.
Original plan:
## Phase D: install / uninstall (the first step that changes things outside the library)
- **Plan, then apply**: every install first shows the exact list of changes (create, symlink, edit), with a dry run in the CLI (`install --dry-run`). Nothing happens until you press Apply.
- RawTherapee and darktable: a symlink `~/.local/share/lensfun/lensfun-manager.xml` → `build/v1/…`. Your existing `leica-lcps.xml` symlink and the `version_2/` folder are **left alone**. The doctor only notes that `leica-lcps.xml` would duplicate entries if you ever move to Lensfun ≥0.3.95.
- **ART (both installs share `~/.config/ART/options`)**:
  - Build `~/.local/share/lensfun-manager/art-db/`: a copy of the newest format-1 stock DB found (currently the one bundled in ART 1.26.12) plus our v1 file.
  - Set `[Lensfun] DBDirectory=<absolute path>`, editing only that one line.
  - A timestamped backup of `options` goes to `~/.local/share/lensfun-manager/backups/`.
  - It refuses while ART is running.
  - The doctor warns when ART's bundled DB is newer than the merged copy (after an ART update), and "Refresh" rebuilds it.
- **Uninstall** removes only what `manifest.json` records with a matching hash, and restores the options line from the backup.
- No sudo and no system paths, as before. Writes are limited to the library, `~/.local/share/lensfun-manager`, `~/.cache/lensfun-manager`, our own file in `~/.local/share/lensfun`, and the one ART options line after you confirm.

Checkpoint: you approve the change list, I apply it, and the doctor must show ✓ for all four installs.

## Phase E: render verification (your choice of app)
- Generate a dot-grid image at the camera's resolution, tagged with the photo's EXIF, in a scratch folder.
- Render it through the chosen app's CLI with a temporary settings dir (`ART_SETTINGS`, `RT_SETTINGS` or darktable `--configdir`):
  - (a) with the **LCP** correction (ART/RT `LcMode` LCP), and
  - (b) with **our Lensfun profile** (Lensfun manual mode with camera and lens set).
  - darktable has no LCP mode, so its (b) is compared with the numeric Adobe model instead.
- Measure dot centroids and report the per-dot displacement (RMS/max px) and a heat-map image. It passes if it agrees with the Phase B residual within 0.2 px.
- GUI: a **Verify** panel (pick app and profile, then Run).

## Tests throughout
Unit tests for parsers, rescale and fits; fixture-sysroot tests for install, uninstall and backup (including "refuses to touch a file not in the manifest"); the existing real-Lensfun probe tests extended to generated files; vitest for the new views.

## Out of scope for this milestone
The entry editor beyond the EXIF name (step 5), Lensfun-submission export (step 6), Flatpak packaging (step 7), and the lensfunpy cross-check (rest of step 3).
