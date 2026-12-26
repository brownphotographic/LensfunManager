# LensFun Manager

Make your own lens profiles work in **ART**, **RawTherapee** and **darktable** on Linux, and have each app **pick the right profile automatically** from the lens name your camera writes into every photo.

All three apps correct lenses with [Lensfun](https://lensfun.github.io/), but getting a custom profile to load can be tricky:

- Each app may read its lens database from a different place, and some (like the ART AppImage) ignore your personal Lensfun folder entirely.
- Older Lensfun versions silently reject profiles in the newer file format.
- A profile is only picked automatically if its name matches what the camera writes exactly (`Summilux-M 1:1.4/50 ASPH.`, not `Summilux-M 50mm f/1.4`).

Lensfun Manager handles all of this:

- It finds out how each installed app really loads lenses.
- It converts Adobe LCP profiles into the Lensfun format they all understand.
- It keeps your profiles in one library and installs them where each app reads them.
- It checks, with a real photo, which profile each app will pick.
- It helps you contribute a lens to Lensfun: it checks and packages your calibration photos.

It works with native, Flatpak and AppImage installs of the apps.

- [Install](#install)
- [Permissions (Flatpak)](#permissions-flatpak)
- [Using it](#using-it)
- [How it works](#how-it-works)
- [What it changes on your computer](#what-it-changes-on-your-computer)
- [Troubleshooting](#troubleshooting)
- [Command line](#command-line)
- [Building from source](#building-from-source)

## Install

### Flatpak (recommended)

1. Make sure Flathub is set up. It is by default on Fedora and most desktops. If not:
   ```sh
   flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
   ```
2. Download `LensfunManager_<version>_x86_64.flatpak` and install it. You can double-click it to open it in GNOME Software, or run:
   ```sh
   flatpak install --user LensfunManager_0.1.0_x86_64.flatpak
   ```
   This also installs the GNOME 50 runtime from Flathub if you don't have it yet.
3. Open **Lensfun Manager** from your app menu, or run `flatpak run io.github.brownphotographic.LensfunManager`.

The first time it opens, the **Setup & permissions** guide checks which folders the app can reach. Normally everything is already in place and you can click **Done**. You can reopen the guide at any time from **Setup → Setup & permissions** in the menu bar. If something the app needs is missing, a warning appears at the top right and the guide opens by itself.

**Updating:** install the new `.flatpak` file the same way. Your profiles and settings stay, because they live in your home folder, not inside the app.

**Uninstalling:**

1. If you want the apps back exactly as they were, first press **② Install → Advanced → Undo the install** in the app.
2. Then run:
   ```sh
   flatpak uninstall --user io.github.brownphotographic.LensfunManager
   ```

### Without Flatpak

Build it from source (see [Building from source](#building-from-source)) and run `npm run tauri dev` in `app/`, or use the `lensfun-manager` command line. The native build needs no permissions setup.

You need at least one of ART, RawTherapee or darktable installed. The checks also use `exiv2` (to read photos the way the apps do) and, for AppImages, `unsquashfs` (package `squashfs-tools`). On Fedora:

```sh
sudo dnf install exiv2 squashfs-tools
```

## Permissions (Flatpak)

A Flatpak app only sees what it's allowed to. Lensfun Manager ships with these permissions, and the Setup guide checks every one of them on your computer:

| What | Flatpak permission | Why |
|---|---|---|
| Run the checks on your computer | `--talk-name=org.freedesktop.Flatpak` | Asks your system which apps are installed (`rpm`, `flatpak`, `ldd`), reads EXIF with `exiv2` like the apps do, checks whether ART is running, and tests each app's own Lensfun library. **This lets the app run commands on your computer outside the sandbox.** |
| Your home folder | `--filesystem=home` | Your profile library, the apps' settings (`~/.config/ART/options` …), Lensfun's user folder `~/.local/share/lensfun`, photos, LCP files, AppImages, Wine/Bottles prefixes |
| The Flatpak builds of the apps | `~/.var/app/us.pixls.art.ART`, `~/.var/app/com.rawtherapee.RawTherapee`, `~/.var/app/org.darktable.Darktable` | Their settings and Lensfun folders. Flatpak keeps these out of `home`, so they're granted one by one. |
| Bottles, read-only | `~/.var/app/com.usebottles.bottles:ro` | Adobe Camera Raw or DNG Converter installed in Bottles keep their LCP profiles here |
| The system, read-only | `--filesystem=host-os:ro` | Natively installed apps, their Lensfun library, and the built-in lens database in `/usr/share/lensfun` |
| Flatpak apps, read-only | `--filesystem=/var/lib/flatpak:ro` | The apps' Flatpak builds and their bundled Lensfun |

### Photos on other drives

Photos in your home folder work as they are. For photos on a NAS share or another disk, give read-only access to that folder. The Setup guide offers this for `/mnt`, `/media` and `/run/media` when they exist.

- **With Flatseal:**
  1. Install [Flatseal](https://flathub.org/apps/com.github.tchx84.Flatseal).
  2. Pick **Lensfun Manager**.
  3. Under **Filesystem → Other files**, add the folder, for example `/mnt:ro`.
- **In a terminal:**
  ```sh
  flatpak override --user --filesystem=/mnt:ro io.github.brownphotographic.LensfunManager
  ```

Close and reopen Lensfun Manager afterwards: Flatpak applies permissions when an app starts.

### If a permission is missing

Someone may have changed it in Flatseal, for example. The guide then lists each missing permission and gives you two ways to fix it:

- the exact Flatseal setting, for example *Session Bus → Talks → add `org.freedesktop.Flatpak`*
- the matching command, ready to copy, for example `flatpak override --user --filesystem=~/.config io.github.brownphotographic.LensfunManager`

To undo every permission change you've made:

```sh
flatpak override --user --reset io.github.brownphotographic.LensfunManager
```

The same check is available on the command line:

```sh
flatpak run --command=lensfun-manager io.github.brownphotographic.LensfunManager access
```

## Using it

The switch at the top chooses what you're doing: **Import** puts lens profiles into your photo apps, and **Contribute** [sends photos of a lens to Lensfun](#contribute-a-lens-to-lensfun).

Import has three steps, shown along the top. It opens on whichever step needs you next. A user guide is built in: **Help → User guide**, or press F1.

### ① Profiles: build your library

Add the lens profiles you want. Most people start from Adobe's LCP profiles, which cover thousands of lenses.

- **Adobe Camera Raw or DNG Converter in Bottles or Wine:** the app finds their profile folder by itself and offers the makers that match your photos. Pick a maker and press **Convert**.
- **LCP files or folders:** choose them and the app shows a preview before adding anything.
- **Don't have Adobe's profiles?** The **Don't have any LCP profiles?** note explains how: Adobe DNG Converter is free and runs in Bottles or Wine.

Each LCP profile is converted to the Lensfun format the apps read. The app reports **how accurate the conversion is**, as the worst error in pixels: under 0.5 px can't be seen. It also shows which corrections each profile carries:

- **D:** distortion
- **F:** colour fringing (TCA)
- **V:** vignetting

Profiles with a large error, or with no lens mount, are left unticked so you can decide.

Adding profiles changes nothing in the apps. Changes wait in ② until you press Install.

### ② Install: put them where each app reads

A list of every profile, with what Install will do to each:

- **add** a new profile
- **overwrite** an installed one with a newer version
- **keep** an installed one
- **remove** one you deleted from the library

Change any row before installing. Tools to find lenses in a long list:

- **Search:** every word must match, in any order (`summilux 50`, `80-200`, `voigtlander nokton`).
- **Filters:** by status, maker, mount, focal length (primes, zooms, ranges), accuracy, and what a profile corrects.
- **Select all / Unselect all:** acts on the rows shown, so you can, for example, unselect every profile at 1 px or worse.

**Built-in profiles are kept by default.** If the apps already ship a profile for a lens, yours is left unticked, and the apps keep using their built-in one. To prefer yours, choose **Show → Replacing built-ins** and tick them. To go back to the built-in ones later, unselect them and install again. Built-in profiles are never deleted: they're only hidden while yours is installed.

Press **Install N changes**. You see exactly what will change, and nothing happens until you confirm. **Close ART first**, because ART rewrites its settings file when it closes. Restart any app that was open: apps read lens profiles when they start.

**Advanced → Undo the install** removes everything Install created and puts ART's setting back.

### ③ Check: confirm with a photo

Choose a photo. For each app, the check:

- reads the camera and lens the way that app does
- loads that app's own Lensfun with its real settings
- tells you which profile it will pick automatically, and whether it's yours

If a profile isn't picked, the diagnosis says why (wrong name, wrong mount, not loaded, file format) and what to do about it. When the only problem is the name, press **Use this name**: the profile takes the exact lens name your camera writes. Then install again.

### Contribute a lens to Lensfun

If Lensfun doesn't have your lens, its volunteers can make a profile from RAW calibration photos. They don't accept data converted from Adobe's LCP files, so **Contribute** works only with photos:

1. **The lens:** type its name or read it from a photo. The app looks it up in the Lensfun database on your computer.
2. **The photos:** the app lists what to shoot for distortion, colour fringing and vignetting, then checks what you add: one camera, the right lens, enough focal lengths and apertures. Fill in what the camera didn't record. Leica M cameras, for example, only estimate the aperture, and Lensfun's service ignores the estimate.
3. **Package and upload:** save a `.tar.gz`, then upload it yourself to [Lensfun's calibration service](https://wilson.bronger.org/calibration). The app sends nothing.

The photos are packaged unchanged, including EXIF such as the serial number and location. The app warns you if any record a location. By uploading, you agree to the service's terms: the resulting lens data is published under CC BY-SA 3.0.

## How it works

**Finding the apps.** For ART, RawTherapee and darktable, the app finds every copy installed natively, as a Flatpak, as an AppImage (read without running it), or as an extracted AppImage. It then works out which Lensfun library each one really uses and which folders that library reads, in which order, from the app's own settings. These rules come from each project's source code and are checked with a live test. See [docs/TECHNICAL.md](docs/TECHNICAL.md).

**Converting profiles.** Adobe LCP profiles describe distortion, fringing and vignetting with models Lensfun 0.3.x doesn't have. For every focal length, the app fits Lensfun's models to Adobe's and keeps the closest fit. It records the worst error in pixels, at your camera's resolution. The profile's main name becomes the exact name your camera writes (from the LCP's alternate names, or from a photo), so auto-matching works.

**One library, every app.** Your profiles live in one folder (by default `~/.local/share/lensfun-manager/library`; you can choose another). Install writes the profiles you chose into one file and makes each app read it:

- **RawTherapee and darktable** (system Lensfun) read `~/.local/share/lensfun` last, so a link there to your installed file is enough.
- **The ART AppImage** reads only its own bundled database. Install builds a merged folder: ART's newest built-in database plus your profiles, with any built-ins you chose to replace left out. It then points ART's `[Lensfun] DBDirectory` setting at that folder.
- **Flatpak builds of the apps** get a copy in their own Lensfun folder.

**Testing for real.** The checks load each app's own Lensfun library and ask it which camera and lens it finds, using the same search the app uses. The answer is therefore what the app itself will do, not a guess.

## What it changes on your computer

- **Nothing in the apps changes until you press Install.** Every Install first shows the exact file changes.
- **What it writes:**
  - your library folder
  - `~/.config/lensfun-manager/`
  - `~/.local/share/lensfun-manager/`
  - `~/.cache/lensfun-manager/`
  - and, when you install:
    - one link or copy, `lensfun-manager.xml`, in each app's Lensfun folder
    - the `[Lensfun] DBDirectory` line in ART's options file
- **ART's options file:** only that one line changes, a backup is saved first, and Install refuses to run while ART is open.
- **Never:**
  - overwrites or deletes a file it didn't create
  - writes outside your home folder
  - needs administrator rights
- **Undo the install** (② Install → Advanced) removes exactly what Install created, if it's unchanged, and restores ART's previous setting.
- **Your other lens files** in `~/.local/share/lensfun` (your own XML files, say) are left as they are.

## Troubleshooting

- **A profile isn't picked automatically.** Run **③ Check** with a photo from that lens. The most common causes:
  - **The name doesn't match the camera's:** press **Use this name** in ③, then install again.
  - **The mount doesn't fit the camera:** a Leica R lens on an M body needs the mount the camera reports.
  - **Your profile is unticked in ② because the app has a built-in profile for that lens:** the app is using its built-in profile instead.
- **ART doesn't show the profile.** Close ART completely and install again: ART rewrites its settings when it closes. Then check that ③ shows ART reading `~/.local/share/lensfun-manager/art-db`.
- **The Flatpak can't see a folder or photo.** Open **Setup → Setup & permissions**. It shows what's missing and the fix. Remember to restart the app after changing permissions.
- **"exiv2 is not installed"** or **"unsquashfs is not installed".** Install `exiv2` or `squashfs-tools` on your system. The Flatpak uses your system's copies.
- **Share a diagnosis.** In ③ Check, use **Copy to clipboard** to get a plain-text report.

## Command line

Everything the app does is also available as `lensfun-manager`. In the Flatpak, run it as `flatpak run --command=lensfun-manager io.github.brownphotographic.LensfunManager`.

```sh
lensfun-manager doctor --image ~/Pictures/L1000123.DNG     # which profile each app picks, and why
lensfun-manager doctor --scan ~/Pictures/2026              # the lens names your cameras write
lensfun-manager library use ~/Documents/Lens\ Library     # choose the library folder
lensfun-manager library import ~/LCP --size 7864x5200 --dry-run
lensfun-manager library learn ~/Pictures/photo.DNG --apply
lensfun-manager library status | remove <id>
lensfun-manager install            # show the plan;  install --apply  to do it
lensfun-manager uninstall          # show the plan;  uninstall --apply
lensfun-manager verify --photo ~/Pictures/photo.DNG
lensfun-manager contribute --distortion ~/calib/lines --vignetting ~/calib/vignetting -o lens.tar.gz
lensfun-manager access             # Flatpak: which permissions are in place
lensfun-manager fit --lcp ~/LCP --size 7864x5200           # conversion accuracy report
```

Add `--json` to `doctor` or `access` for machine-readable output. Commands that change something only show a plan unless you add `--apply`.

## Building from source

Needs Rust (stable), Node 22, and the Tauri 2 Linux dependencies (WebKitGTK 4.1).

```sh
cd app && npm install && npm run tauri dev          # run the app
cargo run --release -p lfm-cli -- doctor             # the command line
cargo test --workspace && (cd app && npm test)       # tests
```

**The Flatpak** is built the same way as BrightTable's: a source build inside `flatpak-builder` against the GNOME 50 runtime, then a single-file bundle.

```sh
# one-time setup
flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50 \
  org.freedesktop.Sdk.Extension.rust-stable//25.08 org.freedesktop.Sdk.Extension.node22//25.08
cd app && npm run build:flatpak
# asks for the new version (x.y.z), then builds
# → target/release/bundle/flatpak/LensfunManager_<version>_x86_64.flatpak
```

`build:flatpak` first runs `bump-version`, as BrightTable's does. It sets the version in the workspace `Cargo.toml` and the `<release>` line in the Flatpak metainfo (what GNOME Software and `flatpak info` show), then prints the release checklist. Options:

- `APP_VERSION=0.2.0 npm run build:flatpak`: no prompt.
- `SKIP_VERSION_BUMP=1 npm run build:flatpak`: keep the version, for a test build.
- `npm run build:flatpak:only`: just build.

Inside the sandbox, the app works on the host as the native build does:

- It reads and writes your real `~/.config` and `~/.local/share`, not `~/.var/app/<id>`, so both builds share one library and one install.
- It reads the system through `/run/host`.
- It runs the tools and the Lensfun test on the host through `flatpak-spawn --host`. The test uses the bundled `lensfun-manager` binary, which needs only libc.

The manifest, `app/flatpak/io.github.brownphotographic.LensfunManager.yml`, explains each permission.

**Layout:**

- `crates/lfm-core`: all the logic (detection, conversion, library, install, checks)
- `crates/lfm-cli`: the command line
- `app/`: the Tauri 2 + React + TypeScript app

See [docs/TECHNICAL.md](docs/TECHNICAL.md) for the verified lookup rules, the conversion maths and the source layout.

## License

Copyright © 2026 Rob Brown.

Lensfun Manager is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License, version 3 or (at your option) any later version. It comes with no warranty. See [LICENSE](LICENSE), or **Help → License** in the app.
