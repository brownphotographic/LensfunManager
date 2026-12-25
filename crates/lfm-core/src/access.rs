//! What the app can reach from inside the Flatpak sandbox, and how to grant
//! what's missing (Flatseal, or a `flatpak override` command).
//!
//! Read-only: it compares what exists on the host (asked through
//! `flatpak-spawn --host`) with what the sandbox can see, and reads
//! `/proc/self/mountinfo` to tell read-only folders from writable ones.
//! Outside Flatpak there's nothing to check.

use crate::ctx::Ctx;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const APP_ID: &str = "io.github.brownphotographic.LensfunManager";

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Need {
    Read,
    ReadWrite,
    /// Run commands on the host.
    Host,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Ok,
    /// Exists on the host, but the sandbox can't see it.
    Missing,
    /// Visible, but read-only where the app needs to write.
    ReadOnly,
    /// Not on this computer: nothing to grant.
    NotPresent,
}

#[derive(Debug, Clone, Serialize)]
pub struct Item {
    pub label: String,
    pub why: String,
    /// The folder as you'd type it (`~/...`), if it's a folder.
    pub path: Option<String>,
    pub need: Need,
    /// Without it the app can't do its job; otherwise it's optional.
    pub required: bool,
    pub state: State,
    /// The Flatpak permission (`--filesystem=` / `--talk-name=` value).
    pub grant: String,
    /// Where to set it in Flatseal.
    pub flatseal: String,
    pub command: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Access {
    pub sandboxed: bool,
    pub app_id: String,
    pub items: Vec<Item>,
    /// Commands for every required permission that's missing.
    pub fix_commands: Vec<String>,
    pub missing_required: usize,
}

/// A candidate before checking.
struct Want {
    label: &'static str,
    why: &'static str,
    path: Option<PathBuf>,
    need: Need,
    required: bool,
    /// Only relevant if it exists on the host (an app's Flatpak folder).
    only_if_present: bool,
}

fn command(flag: &str) -> String {
    format!("flatpak override --user {flag} {APP_ID}")
}

/// Mount points with their read-only flag, from `/proc/self/mountinfo`.
pub fn parse_mountinfo(text: &str) -> Vec<(PathBuf, bool)> {
    let unescape = |s: &str| s.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\");
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split(' ').collect();
            let (mp, opts) = (f.get(4)?, f.get(5)?);
            Some((PathBuf::from(unescape(mp)), opts.split(',').any(|o| o == "ro")))
        })
        .collect()
}

/// Reachable for real: some mount other than the sandbox's own root (a
/// tmpfs) holds `p`. Flatpak creates empty placeholder folders on that tmpfs
/// for its own mounts (e.g. ~/.local/share when `home` isn't granted).
pub fn is_mounted(mounts: &[(PathBuf, bool)], p: &Path) -> bool {
    mounts.iter().filter(|(m, _)| p.starts_with(m)).max_by_key(|(m, _)| m.components().count()).is_some_and(|(m, _)| m != Path::new("/"))
}

/// Read-only if the deepest mount holding `p` is mounted read-only.
pub fn is_read_only(mounts: &[(PathBuf, bool)], p: &Path) -> bool {
    mounts.iter().filter(|(m, _)| p.starts_with(m)).max_by_key(|(m, _)| m.components().count()).is_some_and(|(_, ro)| *ro)
}

fn tilde(ctx: &Ctx, p: &Path) -> String {
    match p.strip_prefix(&ctx.home) {
        Ok(r) if r.as_os_str().is_empty() => "~".into(),
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => p.display().to_string(),
    }
}

/// How a folder is granted: `home`, `~/x`, `/x`, with `:ro` when read is enough.
fn grant_for(ctx: &Ctx, p: &Path, need: Need) -> String {
    let base = if p == ctx.home { "home".to_string() } else { tilde(ctx, p) };
    if need == Need::Read && base != "home" {
        format!("{base}:ro")
    } else {
        base
    }
}

fn wants(ctx: &Ctx) -> Vec<Want> {
    let var = |id: &str| Some(ctx.home.join(".var/app").join(id));
    let mut w = vec![
        Want {
            label: "Run the checks on your computer",
            why: "Asks your system which apps are installed (rpm, flatpak, ldd), reads photos' EXIF with exiv2 like the apps do, checks whether ART is running, and tests each app's own Lensfun library.",
            path: None,
            need: Need::Host,
            required: true,
            only_if_present: false,
        },
        Want {
            label: "Your settings folder",
            why: "The apps' settings (ART's options file, where Install sets the lens folder) and this app's own settings.",
            path: Some(ctx.config_home.clone()),
            need: Need::ReadWrite,
            required: true,
            only_if_present: false,
        },
        Want {
            label: "Your data folder",
            why: "Your profile library, the installed profiles, and Lensfun's user folder (~/.local/share/lensfun) that RawTherapee and darktable read.",
            path: Some(ctx.data_home.clone()),
            need: Need::ReadWrite,
            required: true,
            only_if_present: false,
        },
        Want {
            label: "Your home folder",
            why: "Photos to check, LCP files to import, ART AppImages (~/AppImages), Wine and Bottles prefixes with Adobe's profiles.",
            path: Some(ctx.home.clone()),
            need: Need::Read,
            required: false,
            only_if_present: false,
        },
        Want {
            label: "The system's apps and Lensfun database (read-only)",
            why: "Finds RawTherapee, darktable and ART installed from packages, their Lensfun library, and the built-in lens database in /usr/share/lensfun.",
            path: Some(PathBuf::from("/usr/share")),
            need: Need::Read,
            required: true,
            only_if_present: false,
        },
        Want {
            label: "Apps installed as Flatpaks (read-only)",
            why: "Finds Flatpak builds of the apps and their bundled Lensfun.",
            path: Some(PathBuf::from("/var/lib/flatpak")),
            need: Need::Read,
            required: false,
            only_if_present: true,
        },
        Want {
            label: "ART (Flatpak) settings",
            why: "Install sets ART's lens folder in its options file here.",
            path: var("us.pixls.art.ART"),
            need: Need::ReadWrite,
            required: true,
            only_if_present: true,
        },
        Want {
            label: "RawTherapee (Flatpak) settings",
            why: "Install links your profiles into its Lensfun folder here.",
            path: var("com.rawtherapee.RawTherapee"),
            need: Need::ReadWrite,
            required: true,
            only_if_present: true,
        },
        Want {
            label: "darktable (Flatpak) settings",
            why: "Install links your profiles into its Lensfun folder here.",
            path: var("org.darktable.Darktable"),
            need: Need::ReadWrite,
            required: true,
            only_if_present: true,
        },
        Want {
            label: "Bottles (Flatpak), read-only",
            why: "Adobe Camera Raw or DNG Converter installed in Bottles keep their LCP profiles here.",
            path: var("com.usebottles.bottles"),
            need: Need::Read,
            required: false,
            only_if_present: true,
        },
    ];
    // Other drives: photos on a NAS or USB disk.
    for (label, p) in [("Drives under /mnt (read-only)", "/mnt"), ("Drives under /media (read-only)", "/media")] {
        w.push(Want { label, why: "Only needed if your photos are on these drives (a NAS share, a USB disk).", path: Some(PathBuf::from(p)), need: Need::Read, required: false, only_if_present: true });
    }
    let user = ctx.home.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    w.push(Want {
        label: "Removable drives (read-only)",
        why: "Only needed if your photos are on a disk GNOME mounts under /run/media.",
        path: Some(PathBuf::from(format!("/run/media/{user}"))),
        need: Need::Read,
        required: false,
        only_if_present: true,
    });
    w
}

/// Decide each item from the facts (testable without a sandbox).
fn assess(ctx: &Ctx, wants: Vec<Want>, host_ok: bool, on_host: &dyn Fn(&Path) -> bool, visible: &dyn Fn(&Path) -> bool, mounts: &[(PathBuf, bool)]) -> Vec<Item> {
    wants
        .into_iter()
        .filter_map(|w| {
            let (state, grant, flatseal, flag) = match &w.path {
                None => (
                    if host_ok { State::Ok } else { State::Missing },
                    "org.freedesktop.Flatpak".to_string(),
                    "Session Bus → Talks → add org.freedesktop.Flatpak".to_string(),
                    "--talk-name=org.freedesktop.Flatpak".to_string(),
                ),
                Some(p) => {
                    // /usr is seen under /run/host in the sandbox.
                    let system = p.starts_with("/usr");
                    let seen = if system { ctx.sys(&p.to_string_lossy()) } else { p.clone() };
                    let present = system || !w.only_if_present || on_host(p);
                    let state = if !present {
                        State::NotPresent
                    } else if !visible(&seen) {
                        State::Missing
                    } else if w.need == Need::ReadWrite && is_read_only(mounts, &seen) {
                        State::ReadOnly
                    } else {
                        State::Ok
                    };
                    let grant = if system { "host-os:ro".to_string() } else { grant_for(ctx, p, w.need) };
                    let flatseal = match grant.as_str() {
                        "host-os:ro" => "Filesystem → All system libraries, executables and static data (read-only)".to_string(),
                        "home" => "Filesystem → All user files".to_string(),
                        g => format!("Filesystem → Other files → add {g}"),
                    };
                    let flag = format!("--filesystem={grant}");
                    (state, grant, flatseal, flag)
                }
            };
            // A folder that isn't on this computer needs nothing: leave it out.
            (state != State::NotPresent).then(|| Item {
                label: w.label.into(),
                why: w.why.into(),
                path: w.path.as_ref().map(|p| tilde(ctx, p)),
                need: w.need,
                required: w.required,
                state,
                grant,
                flatseal,
                command: command(&flag),
            })
        })
        .collect()
}

pub fn check(ctx: &Ctx) -> Access {
    if !ctx.sandboxed {
        return Access { sandboxed: false, app_id: APP_ID.into(), items: vec![], fix_commands: vec![], missing_required: 0 };
    }
    let wants = wants(ctx);
    let host_ok = ctx.run("true", &[]).is_some_and(|o| o.ok());
    // One host call: which of the optional folders exist there.
    let paths: Vec<String> = wants.iter().filter(|w| w.only_if_present).filter_map(|w| w.path.as_ref().map(|p| p.to_string_lossy().into_owned())).collect();
    let mut args: Vec<&str> = vec!["-c", "for p; do [ -e \"$p\" ] && printf '%s\\n' \"$p\"; done", "sh"];
    args.extend(paths.iter().map(String::as_str));
    let present: Vec<String> = if host_ok { ctx.run("sh", &args).map(|o| o.stdout.lines().map(String::from).collect()).unwrap_or_default() } else { vec![] };
    // A Flatpak app's folder counts only while that app is installed (a
    // leftover folder from an uninstalled app needs no permission).
    let installed: Vec<String> = ctx.run("flatpak", &["list", "--app", "--columns=application"]).filter(|o| o.ok()).map(|o| o.stdout.lines().map(|l| l.trim().to_string()).collect()).unwrap_or_default();
    let var_app = ctx.home.join(".var/app");
    let on_host = |p: &Path| {
        present.iter().any(|x| Path::new(x) == p)
            && match p.strip_prefix(&var_app) {
                Ok(id) => installed.iter().any(|i| Path::new(i) == id),
                Err(_) => true,
            }
    };
    let mounts = parse_mountinfo(&std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default());
    let items = assess(ctx, wants, host_ok, &on_host, &|p: &Path| p.exists() && is_mounted(&mounts, p), &mounts);
    finish(items)
}

fn finish(items: Vec<Item>) -> Access {
    let bad: Vec<&Item> = items.iter().filter(|i| i.required && i.state != State::Ok).collect();
    let mut fix_commands: Vec<String> = bad.iter().map(|i| i.command.clone()).collect();
    fix_commands.dedup();
    Access { sandboxed: true, app_id: APP_ID.into(), missing_required: bad.len(), fix_commands, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::FakeRunner;

    #[test]
    fn mountinfo_read_only_uses_the_deepest_mount() {
        let m = parse_mountinfo(
            "1 0 0:1 / / rw,nosuid - tmpfs tmpfs rw\n2 1 0:2 /home/u /home/u rw - btrfs x rw\n3 2 0:3 /x /home/u/.var/app/com.usebottles.bottles ro - btrfs x rw\n4 1 0:4 / /run/host/usr ro - btrfs x ro\n5 2 0:5 / /home/u/My\\040Disk rw - x x rw\n",
        );
        assert!(!is_read_only(&m, Path::new("/home/u/.config")));
        assert!(is_read_only(&m, Path::new("/home/u/.var/app/com.usebottles.bottles/data")));
        assert!(is_read_only(&m, Path::new("/run/host/usr/share/lensfun")));
        assert!(!is_read_only(&m, Path::new("/home/u/My Disk/a")));
        assert!(is_mounted(&m, Path::new("/home/u/.config")));
        assert!(!is_mounted(&m, Path::new("/home/other/.config")), "only the sandbox's root tmpfs");
    }

    #[test]
    fn missing_folders_get_flatseal_steps_and_commands() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::fixture(dir.path(), FakeRunner::default());
        ctx.sandboxed = true;
        let home = ctx.home.clone();
        let art = home.join(".var/app/us.pixls.art.ART");
        let rt = home.join(".var/app/com.rawtherapee.RawTherapee");
        let bottles = home.join(".var/app/com.usebottles.bottles");
        // On the host: ART and Bottles Flatpaks and /mnt; not RawTherapee's.
        let on_host = |p: &Path| p == art || p == bottles || p == Path::new("/mnt");
        // The sandbox sees home and /usr, plus Bottles (read-only) - not ART's folder or /mnt.
        let usr = ctx.sys("/usr/share");
        let visible = |p: &Path| (p.starts_with(&home) && !p.starts_with(&art)) || p == usr;
        let mounts = vec![(PathBuf::from("/"), false), (bottles.clone(), true), (ctx.config_home.clone(), true)];
        let a = finish(assess(&ctx, wants(&ctx), true, &on_host, &visible, &mounts));
        let get = |l: &str| a.items.iter().find(|i| i.label.starts_with(l)).unwrap_or_else(|| panic!("{l}"));
        assert_eq!(get("Run the checks").state, State::Ok);
        assert_eq!(get("The system").state, State::Ok);
        assert_eq!(get("ART (Flatpak)").state, State::Missing);
        assert_eq!(get("ART (Flatpak)").command, format!("flatpak override --user --filesystem=~/.var/app/us.pixls.art.ART {APP_ID}"));
        assert_eq!(get("ART (Flatpak)").flatseal, "Filesystem → Other files → add ~/.var/app/us.pixls.art.ART");
        assert_eq!(get("Bottles").state, State::Ok, "read-only is enough for Bottles");
        assert_eq!(get("Your settings").state, State::ReadOnly);
        assert_eq!(get("Drives under /mnt").state, State::Missing);
        assert_eq!(get("Drives under /mnt").grant, "/mnt:ro");
        assert!(!a.items.iter().any(|i| i.label.starts_with("RawTherapee")), "not installed: not listed");
        assert!(!a.items.iter().any(|i| i.label.contains("/media")));
        assert_eq!(a.missing_required, 2);
        assert_eq!(a.fix_commands.len(), 2);
    }

    #[test]
    fn host_commands_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = Ctx::fixture(dir.path(), FakeRunner::default());
        ctx.sandboxed = true;
        let a = finish(assess(&ctx, wants(&ctx), false, &|_| false, &|_| true, &[]));
        assert_eq!(a.items[0].state, State::Missing);
        assert_eq!(a.fix_commands, vec![format!("flatpak override --user --talk-name=org.freedesktop.Flatpak {APP_ID}")]);
    }
}
