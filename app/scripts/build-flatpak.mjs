#!/usr/bin/env node
// Builds and bundles the Flatpak - same approach as BrightTable's
// scripts/build-flatpak.mjs: a real source build inside flatpak-builder's
// sandbox against the GNOME 50 runtime, then a single-file bundle.
//
// Runs on the host. One-time setup: flatpak-builder, plus
//   flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50 \
//     org.freedesktop.Sdk.Extension.rust-stable//25.08 org.freedesktop.Sdk.Extension.node22//25.08
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = dirname(fileURLToPath(import.meta.url));
const appDir = join(scriptDir, "..");
const repoDir = join(appDir, "..");
const appId = "io.github.brownphotographic.LensfunManager";
const manifest = join(appDir, "flatpak", `${appId}.yml`);
const buildDir = join(appDir, "flatpak-build");
const flatpakRepo = join(appDir, "flatpak-repo");

if (!existsSync(manifest)) {
  throw new Error(`Expected Flatpak manifest not found: ${manifest}`);
}

for (const tool of ["flatpak-builder", "flatpak"]) {
  try {
    execFileSync("which", [tool], { stdio: "ignore" });
  } catch {
    throw new Error(`${tool} not found on PATH - see the one-time setup at the top of this script.`);
  }
}

// The version lives in the workspace Cargo.toml ([workspace.package]).
const cargoToml = join(repoDir, "Cargo.toml");
const version = readFileSync(cargoToml, "utf8").match(/^version = "(\d+\.\d+\.\d+)"/m)?.[1];
if (!version) throw new Error(`Could not read version from ${cargoToml}`);

const metainfo = readFileSync(join(appDir, "flatpak", `${appId}.metainfo.xml`), "utf8");
if (!metainfo.includes(`<release version="${version}"`)) {
  console.warn(`Warning: metainfo.xml has no <release version="${version}"> entry - add one for this release.`);
}

console.log(`Building Flatpak for ${appId} (app version ${version})`);
execFileSync("flatpak-builder", ["--force-clean", "--repo", flatpakRepo, buildDir, manifest], {
  cwd: appDir,
  stdio: "inherit",
});

const outputPath = join(repoDir, "target", "release", "bundle", "flatpak", `LensfunManager_${version}_x86_64.flatpak`);
mkdirSync(dirname(outputPath), { recursive: true });

console.log(`Bundling ${outputPath}`);
// --runtime-repo: installing the bundle fetches the GNOME runtime from Flathub if needed.
execFileSync("flatpak", ["build-bundle", "--runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo", flatpakRepo, outputPath, appId], { cwd: appDir, stdio: "inherit" });

console.log(`Done: ${outputPath}`);
console.log(`Install locally with: flatpak install --user ${outputPath}`);
