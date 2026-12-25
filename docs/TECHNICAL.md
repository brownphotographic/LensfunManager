# Lensfun Manager: technical notes

How the app works under the hood, read from each project's source and checked on Fedora 45 with the live probe. For using the app, see the [README](../README.md).

## Converting LCP / acm profiles to format 1

```sh
lensfun-manager fit --lcp "~/Documents/Camera and Lens Profiles/Adobe LCP" --size 7864x5200
#   --source lcp|xml|both     fit from the LCPs (default), from a v2 acm XML (--xml FILE), or LCPs compared with the XML
#   --corrections dist,tca,vign
#   --lens Summilux           only matching lenses
#   --emit out.xml --mount "Leica M" [--maker Leica]   write a format-1 file (never overwrites)
```

Read-only unless `--emit` is given. For each lens and focal length, `fit` fits ptlens, poly5 and poly3 and keeps the one with the smallest worst-case error. It reports that error and the RMS error in pixels at `--size`, with a free uniform zoom, since apps auto-scale anyway. Colour fringing is fitted to poly3. Vignetting converts exactly to `pa`. The optical centre becomes `<center>`. The primary `<model>` is the EXIF name the LCP lists in `AlternateLensNames`.

## The profile library

The GUI's **Library** tab, or the CLI:

```sh
lensfun-manager library use ~/Documents/Lens\ Library        # first run: choose the folder (remembered)
lensfun-manager library import "~/Documents/Camera and Lens Profiles/Adobe LCP" --size 7864x5200 [--dry-run]
lensfun-manager library learn ~/Pictures/photo.DNG --apply   # EXIF lens name + mount from the camera
lensfun-manager library check --photo ~/Pictures/photo.DNG   # load the build into every app's own Lensfun
lensfun-manager library status | remove <id>
```

- **What it writes.** The library folder gets `manifest.json`, `sources/<hash>/` (copies of imported files, never modified) and `build/v1|v2/lensfun-manager.xml`. The folder choice goes in `~/.config/lensfun-manager/config.json`. Nothing else is written; apps don't see the build until the install step.
- **Folder safety.** A folder with a foreign `manifest.json`, `sources/` or `build/` is refused. Removing a profile deletes only its copied source.
- **Defaults.**
  - Primary name: the EXIF spelling from the LCP's `AlternateLensNames`.
  - Maker: the LCP's `Make`. Lensfun's stock Leica lenses use the same "Leica Camera AG".
  - Mount: guessed from the name ("-M" → Leica M) until a photo confirms it.
  - Profiles with a worst error of 2 px or more are left unticked.
- **Mount.** It is the lens's own mount. Lensfun drops a lens that has none (`lens.cpp:348`). Auto-match and the manual list only offer a lens whose mount is the camera's mount or one of that mount's `<compat>` mounts (`database.cpp:1220-1260`). In the stock DB, Leica L accepts Leica M, and Leica M does not accept Leica R. Import leaves lenses with no mount unticked.
- **Names and split zooms.** Older Adobe profiles (Leica R, S HC) have only `LensPrettyName`, which becomes the name. Zooms profiled as one LCP per focal length (", 21 mm") merge into one lens with every focal length, and all their source files are kept.
- **Stock name clashes.** Lensfun compares names case-insensitively with spaces collapsed (`auxfun.cpp:335`). It keeps only one entry per maker + name + crop factor, the one loaded last: on insert, `_lf_ptr_array_insert_unique` removes the older equal entries (`auxfun.cpp:277-299`). So `check` reports two cases:
  - **replaces**: same maker and name. Yours wins in RawTherapee and darktable, which load the user folder last.
  - **competes**: same name, different maker. Both stay loaded and auto-match may pick either.

## Installing into the apps

The GUI's **Install** tab, or `lensfun-manager install` (a dry run; add `--apply`), `uninstall [--apply]`, and `verify [--photo F]`.

What it does, from each app's verified lookup:

| App (here) | How its Lensfun loads | What install does |
|---|---|---|
| RawTherapee, darktable (system Lensfun 0.3.4) | `Load()`: stock DB, then `~/.local/share/lensfun` **last** (`database.cpp:124`) | symlink `~/.local/share/lensfun/lensfun-manager.xml` → library `build/v1/` (a copy for Flatpak) |
| ART with `DBDirectory=share/lensfun` (relative → its bundle only) | `LoadDirectory(<bundle>/share/lensfun)` only | builds `~/.local/share/lensfun-manager/art-db` (newest stock DB found + the build) and sets `[Lensfun] DBDirectory` in `~/.config/ART/options` to its **absolute** path |
| ART with an empty DBDirectory | `Load()` like RT | the shared symlink is enough |

Safety rules, all covered by `tests/install.rs`:
- **Plan, then apply.** Apply re-plans and refuses if anything differs from the plan you reviewed (by fingerprint).
- **Refuses while ART runs.** It checks `/proc/*/comm` for `.ART.bin`, `ART`, `.ART-cli.bin` and `ART-cli`, because ART rewrites its whole options file on exit. In the Flatpak, which has its own `/proc`, it lists the host's processes with `ps` instead, and refuses if that fails.
- **Options file edits are minimal.** Only the one line changes; every other byte is kept and symlinks are followed. A backup goes to `~/.local/share/lensfun-manager/backups/` first.
- **Never replaces what it didn't make.** It never replaces a file it didn't create, and never writes outside your home folder.
- **Uninstall is exact.** Every created item is recorded in `~/.local/share/lensfun-manager/install.json`. Uninstall removes only those items, and only if they are unchanged, and puts the old `DBDirectory` value back.
- **Stock entries you replace stay out of the merged folder.** Lensfun keeps one entry per maker + name + crop factor (the last one loaded), and the order within a flat folder is undefined.
- **The merged folder follows the library.** Each library change refreshes it and any copies, but never the options file.
- **Restart open apps.** An app that was open during install must be restarted, because Lensfun reads its database when the app starts.

## What the doctor does

1. **Detects every install**. Native installs come from `PATH`, with the version from `rpm`. Flatpaks come from `flatpak info --show-location`. AppImages are read *without running them*: the squashfs payload is located from the ELF header and listed or extracted with `unsquashfs`. Extracted `squashfs-root` bundles and `.desktop` launchers are found too.
2. **Identifies the Lensfun each app really uses**. For native installs that's `ldd` plus `rpm -qf`. For bundled copies it's the library inside the bundle. The compiled-in constants (`version_N`, `CONF_DATADIR`, `SYSTEM_DB_UPDATE_PATH`) are read from the library's string table.
3. **Reads the app's options** (`[Lensfun] DBDirectory`: the global file in the app's base dir, then the user's) and applies the verified rules below to list, in order, every directory the app reads and every directory it ignores, with the reason.
4. **Runs a live probe**. It loads *that app's own* `liblensfun` (in a child process: `lensfun-manager __probe`), with the same paths and the same lens-search strategy as the app. It then reports which files load, Lensfun's own error messages, whether the camera from EXIF is found, and which lens would be auto-selected.
5. **Runs what-ifs**. It writes the relevant entries of your XML as format-1 files (with and without the camera's EXIF lens string as an alias) to `~/.cache/lensfun-manager/whatif/`, then probes again. That shows whether fixing the format alone would be enough.

The doctor writes nothing outside `~/.cache/lensfun-manager/`, which holds AppImage extracts and what-if files.

## Verified lookup rules

Everything below was read from source (tags noted) and confirmed on Fedora 45 by the live probe.

## Lensfun 0.3.4 (`libs/lensfun/database.cpp`, `auxfun.cpp`)

| Rule | Where |
|---|---|
| `LF_MAX_DATABASE_VERSION` = **1** (`version_1` subdirs). | `include/lensfun/lensfun.h.in:62` |
| `Load()` reads exactly **one** of: `CONF_DATADIR/version_1` (Fedora: `/usr/share/lensfun/version_1`), `/var/lib/lensfun-updates/version_1`, or `~/.local/share/lensfun/updates/version_1`. **The newest `timestamp.txt` wins.** | `database.cpp:94-122` |
| Timestamp: −1 if the dir is missing or empty, 0 if it has no `timestamp.txt`. | `auxfun.cpp:464-484` |
| Then it **always** reads `$XDG_DATA_HOME/lensfun` (usually `~/.local/share/lensfun`): only `*.xml` directly inside, **no sub-directories**. So `~/.local/share/lensfun/version_1/` or `version_2/` is never read. | `database.cpp:124`, `63-92` |
| `Load()` reports success if *any* file loaded, from the system dir *or* the user dir. | `database.cpp:126` |
| A file with `<lensdatabase version="2">` fails on its first element: **nothing in it loads**. | `database.cpp:216-221` |
| An unknown model (e.g. `model="acm"`) is a hard parse error. Parsing stops, and everything after it in the file is lost. | `database.cpp:326-339` |
| A lens needs a model, a mount and a crop factor (`lfLens::Check`); calibration is optional. | `lens.cpp:344-354`, `database.cpp:587` |
| Matching: the lens must be mount-compatible with the camera, the crop factor must be ≥ 0.96× the lens's, and the model is fuzzy-matched word by word (`lfFuzzyStrCmp`). | `lens.cpp:1339-1471` |

## Lensfun master / 0.3.95+ (for reference)

Same structure with `version_2`. `acm` is accepted for distortion, TCA and vignetting. `Load()` success is decided by the system DB alone, and the user dir is still flat (`database.cpp:78-102`).

## ART (artpixls/ART, tag 1.26.12)

| Rule | Where |
|---|---|
| `[Lensfun] DBDirectory` is read from `<base>/options`, then from `~/.config/ART/options`, which overrides it. | `src/gui/options.cc:2035`, `2811-2862` |
| **Empty**: `Load()` (the default lookup above). Only if that fails: `LoadDirectory(<base>/share/lensfun)`. | `src/engine/init.cc:98-102` |
| **Absolute**: `LoadDirectory(value)` only. **Relative**: `LoadDirectory(<base>/value)` only. No default lookup, so `~/.local/share/lensfun` is **not** read. | `src/engine/init.cc:103-108` |
| `LoadDirectory` loads only the `*.xml` files directly in that dir. | `src/engine/rtlensfun.cc:334-363` |
| The AppImage ships `DBDirectory=share/lensfun`, i.e. its own bundled DB, and bundles **Lensfun 0.3.4** built from source with prefix `/usr/local`. | AppImage `options`; `.github/workflows/linux.yml:107-113` |
| Auto-match: `FindCamerasExt(Make, Model)`, then `FindLenses(cam, NULL, lens)`, then splits "maker model" at each space. | `src/engine/rtlensfun.cc:412-460` |
| Lens string = `Exiv2::lensName` (for Leica DNGs, `Exif.Photo.LensModel`); empty, `---` or `(123)` becomes `Unknown`. | `src/engine/imagedata.cc:329-368` |
| "Manual from database" lists every loaded lens, so a lens is listed if and only if its file loaded. | `src/gui/lensprofile.cc:789-798` |
| The default lens mode is "exif": corrections embedded in the file first, then Lensfun auto-match. Leica DNGs carry none, so Lensfun is used. | `src/engine/iptransform.cc:600-610` |
| On a new ART version, a **relative** user `DBDirectory` is reset to the bundle's value; an absolute one is kept. | `src/gui/options.cc:2859-2861` |
| On window close, the GUI rewrites the whole options file from memory, so edits made while ART runs are lost. | `src/gui/rtwindow.cc:1149`, `src/gui/options.cc:2205` |

## RawTherapee (tag 5.13)

Empty or absolute `DBDirectory` → `LFDatabase::init(value)`; empty means `Load()`. Relative → `<base>/value`. A build-time bundle dir is used only as a fallback, and distro packages have none (`rtengine/init.cc:66-78`). Auto-match uses the same split-maker strategy as ART (`rtengine/rtlensfun.cc:621-660`).

## darktable (release-5.6.1)

There's no config key. With Lensfun < 0.3.95 it calls `Load()`. Only if that fails does it retry with `HomeDataDir` pointed at `<datadir>/../lensfun/version_N` (`src/iop/lens.cc:3342-3395`). Auto-match uses the raw EXIF Make/Model (`src/common/exif.cc:1412`) and `FindLenses(cam, NULL, lens)`, with the lens cut at `" or "` / `" ("`. There's no maker splitting (`src/iop/lens.cc:3405-3502`).

## Adobe LCP vs Lensfun coordinates (Phase A, verified by rendering)

| Model | Radius unit | Where |
|---|---|---|
| Adobe LCP, as ART and RT apply it | r = d / fx, fx = `FocalLengthX` × max(W, H) px; if absent, fx = (f₃₅ / **35**) × max(W, H). The centre defaults to 0.5, 0.5. | ART `src/engine/lcp.cc:111-145`, RT `rtengine/lcp.cc:122-128` |
| Lensfun 0.3.4 `ptlens` / `poly3` / `poly5`, TCA | r = 1 at half the **shorter** side of the calibration sensor | `libs/lensfun/modifier.cpp:160-250` |
| Lensfun 0.3.4 vignetting `pa` | r = 1 at the **corner** (half diagonal) | `libs/lensfun/mod-color.cpp:29-37` |
| Lensfun ≥0.3.95 `acm` | r in units of focal length on a 36 × 24 mm diagonal (÷36 for 3:2) | `libs/lensfun/modifier.cpp:79` (master) |

- The 139 LCP entries on the development machine that state `FocalLengthX` imply a median 35-mm-equivalent long side of 35.07 mm, matching ART's ÷35.
- Rendered check: a 3000 × 2000 dot grid tagged as M10-R + Summilux-M 50, through `ART-cli` with the Summilux LCP. The ÷35 model reproduces ART's output to RMS 0.039 px (max 0.084 px), while ÷36 is off by up to 0.80 px.
- So `lensfun-convert-lcp`'s acm output, applied by Lensfun ≥0.3.95, is about 2.8 % off in radius compared with ART's LCP correction.
- Lensfun 0.3.4 `LoadDirectory` is flat and loads in directory order. A lens with the same maker, model and crop factor **replaces** the earlier one (`database.cpp:63-92`, `1340-1344`, `auxfun.cpp:277-299`).

Two `lensfun-convert-lcp` problems, found while building the converter, both visible in its v2 output on the development machine:
- It ignores `FocalLengthX`. The Apo-Summicron-M 35 LCP for the M10-R gives 1.071452, so the converted curve is off by about 7 % in radius.
- It writes Adobe's `ApertureValue`, which is APEX (2.970854 = f/2.8, 6.918863 = f/11), into Lensfun's f-number `aperture`. Lensfun Manager converts it with N = 2^(AV/2). ART also compares the APEX value with the photo's f-number when it picks an LCP vignetting entry (`src/engine/lcp.cc:327-390`).

## Rendering through each app's CLI (Phase A, tested)

All three CLIs apply Lensfun to a TIFF tagged with EXIF Make/Model/LensModel/FocalLength, including **auto-match from the EXIF lens name**. None of them touch the user's settings when given a scratch config dir. Examples are in `docs/phase-a/`.

- **ART-cli** (`<AppImage> --cli`, or `squashfs-root/ART-cli`): `ART_SETTINGS=<dir> ART-cli -q -Y -t -p x.arp -o out.tif -c in.tif`. The `[LensProfile]` keys are `LcMode` (`none`/`lfauto`/`lfmanual`/`lcp`/`exif`), `LCPFile`, `UseDistortion`, `UseVignette`, `UseCA`, `LFCameraMake`, `LFCameraModel`, `LFLens` (= Lensfun maker + " " + model). ART-cli writes an `options` file into its settings dir on every start.
- **rawtherapee-cli**: `RT_SETTINGS=<dir>`, same flags and same `[LensProfile]` keys; pp3 version 353.
- **darktable-cli**: `darktable-cli in.tif x.xmp out.tif --apply-custom-presets 0 --core --configdir <dir> --library :memory:`. The XMP history has `lens` at modversion 10 with a 356-byte params blob. method=1, flags=7 and *empty* camera/lens strings make darktable auto-detect from EXIF.
- On the stock Elmarit-M 28, all three moved the corner dot to (36.6, 41.2) within 0.1 px of each other.

## Flatpak builds of the apps

The paths are modelled but **not yet verified against a live install**, because none of the three is installed as a Flatpak on the development machine. `/app/...` maps to `flatpak info --show-location`/files, and the user data dir is `~/.var/app/<id>/data/lensfun`.

## Findings on the development machine (2026-12-24)

These come from `doctor` with a Leica M10-R DNG (coded Summilux-M 50 ASPH):

1. **ART (AppImage, really 1.26.12 even though the file is named `art1.26.7.appimage`) reads only its bundled `share/lensfun`.** This is because of `DBDirectory=share/lensfun`. `~/.local/share/lensfun` is never consulted.
2. **RawTherapee 5.13 and darktable 5.6.1 (Fedora, Lensfun 0.3.4) do read `~/.local/share/lensfun`, but reject `leica-lcps.xml` outright:** `Database version is 2, but newest supported is only 1!` Its `acm` models would also be fatal in a v1 file. They currently get their stock DB from `~/.local/share/lensfun/updates/version_1`, whose timestamp is newer than `/usr/share/lensfun`'s.
3. **The camera writes `Summilux-M 1:1.4/50 ASPH.`, but the XML calls the lens `Summilux-M 50mm f/1.4 Asph.`.** With every app's own Lensfun, the format-fixed file still does **not** auto-match. Adding the EXIF string as the entry's `<model>` makes all three auto-select it (score 85).

So making a profile work everywhere takes three things: a **format-1** rendition (ptlens/poly3 fitted from acm, step 4), the **EXIF lens string as the primary model name**, and installing it where each app reads. For ART that means pointing `DBDirectory` at a merged directory (step 2; this changes your ART options, so the app will ask first).

## Layout

```
crates/lfm-core/src/
  apps/{art,rawtherapee,darktable}.rs   per-app facts + DB-path rule (add an app = add a file)
  detect.rs     installs, launchers, AppImage/Flatpak/native
  appimage.rs   squashfs offset, list/cat/extract via unsquashfs
  options.rs    GLib key-file + DBDirectory precedence
  libinfo.rs    which liblensfun, its version and compiled-in paths
  lookup.rs     the rules above -> ordered sources with reasons
  dbscan.rs     what's physically in a DB dir
  xmlinspect.rs structural XML read (version, entries, calibration models)
  exif.rs       exiv2-based identity, app-specific lens-name sanitising
  probe.rs      FFI probe against a given liblensfun (child process)
  whatif.rs     format-1 renditions with/without EXIF alias
  doctor.rs     orchestration, findings, plain-language summary
  render.rs     text output
```

