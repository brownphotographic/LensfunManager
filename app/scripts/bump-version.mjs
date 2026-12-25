#!/usr/bin/env node
// Sets the app version before a Flatpak build - BrightTable's
// scripts/bump-version.mjs without its Immich parts.
//
// The version lives in the workspace Cargo.toml ([workspace.package]), which
// every crate and tauri.conf.json (no "version" of its own) inherit. It's set
// by hand (prompted for, or via APP_VERSION) rather than auto-incremented, so
// whoever cuts the build decides major/minor/patch.
//
// SKIP_VERSION_BUMP=1 skips everything, for local iteration builds.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline/promises";
import { stdin, stdout } from "node:process";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const versionFormat = /^\d+\.\d+\.\d+$/;

if (process.env.SKIP_VERSION_BUMP) {
  console.log("SKIP_VERSION_BUMP set - leaving the version untouched.");
  process.exit(0);
}

const cargoTomlPath = join(scriptDir, "..", "..", "Cargo.toml");
const cargoToml = readFileSync(cargoTomlPath, "utf8");
const versionLine = /^version = "(\d+)\.(\d+)\.(\d+)"/m;
const match = cargoToml.match(versionLine);
if (!match) {
  throw new Error(`Could not find a "version = "x.y.z"" line in ${cargoTomlPath}`);
}
const currentVersion = match[0].match(/"(.+)"/)[1];

let nextVersion = process.env.APP_VERSION;
if (nextVersion && !versionFormat.test(nextVersion)) {
  throw new Error(`APP_VERSION "${nextVersion}" isn't in x.y.z form.`);
}

if (!nextVersion) {
  if (!stdin.isTTY) {
    throw new Error(
      "No APP_VERSION set and this isn't a TTY to prompt on. " +
        "Set APP_VERSION=x.y.z (the new app version), or SKIP_VERSION_BUMP=1, and re-run.",
    );
  }
  console.log("\n>>> bump-version.mjs is waiting for input <<<");
  const rl = createInterface({ input: stdin, output: stdout });
  while (!nextVersion) {
    const answer = (await rl.question(`App version (current: ${currentVersion}, x.y.z): `)).trim();
    if (!versionFormat.test(answer)) {
      console.log(`"${answer}" isn't in x.y.z form, try again.`);
    } else if (answer === currentVersion) {
      console.log(`"${answer}" is the current version, enter a new one.`);
    } else {
      nextVersion = answer;
    }
  }
  rl.close();
}

writeFileSync(cargoTomlPath, cargoToml.replace(versionLine, `version = "${nextVersion}"`));
console.log(`Set version: ${currentVersion} -> ${nextVersion}`);

// The Flatpak's AppStream metadata carries its own <release> version, which
// `flatpak info`, GNOME Software and Flatseal show as "the version". Nothing
// else updates it, so without this every build would look like the same
// release.
const metainfoPath = join(scriptDir, "..", "flatpak", "io.github.brownphotographic.LensfunManager.metainfo.xml");
const metainfo = readFileSync(metainfoPath, "utf8");
const releaseLine = /<release version="[^"]*" date="[^"]*" \/>/;
if (!releaseLine.test(metainfo)) {
  throw new Error(`Could not find a "<release version=... date=.../>" line in ${metainfoPath}`);
}
// Your local date (toISOString would give the UTC one, a day off in the evening).
const releaseDate = new Date().toLocaleDateString("sv-SE");
// AppStream's version is shown to users: "1.1.0" reads as "1.1".
const displayVersion = /^\d+\.\d+\.0$/.test(nextVersion) ? nextVersion.slice(0, -2) : nextVersion;
writeFileSync(metainfoPath, metainfo.replace(releaseLine, `<release version="${displayVersion}" date="${releaseDate}" />`));
console.log(`Set Flatpak metainfo release to ${displayVersion} (${releaseDate}).`);

// `git tag` snapshots the last *commit*, not the working tree: commit first.
console.log(
  `\nRelease checklist (commit/push BEFORE creating the release):\n` +
    `  1. Build/test as needed - the Flatpak build reads this working tree directly, no tag required.\n` +
    `  2. git add -u && git commit -m "${nextVersion}"\n` +
    `  3. git push origin main\n` +
    `  4. gh release create v${nextVersion} --target main --generate-notes   # tag MUST be "v${nextVersion}"\n`,
);
