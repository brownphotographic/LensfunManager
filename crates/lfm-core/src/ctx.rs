//! Environment the doctor runs against: home dir, a sysroot for system paths,
//! and a pluggable runner for external commands - so tests can point the
//! whole thing at a fixture tree with canned command output.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct CmdOutput {
    pub status: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOutput {
    pub fn ok(&self) -> bool {
        self.status == 0
    }
}

/// Runs external tools (`ldd`, `rpm`, `flatpak`, `unsquashfs`, `exiv2`).
/// Returns `None` when the program cannot be started at all (not installed).
pub trait CommandRunner: Send + Sync {
    fn run(&self, program: &str, args: &[&str]) -> Option<CmdOutput>;
}

pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Option<CmdOutput> {
        let out = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .output()
            .ok()?;
        Some(CmdOutput {
            status: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// Inside the Flatpak sandbox: runs the tools on the host through
/// `flatpak-spawn --host`, because the apps, their libraries and tools like
/// `rpm` or `exiv2` live there, not in the sandbox's runtime. Paths under the
/// sandbox's view of the host (`/run/host/...`) are given back as host paths.
pub struct HostRunner;

/// Where Flatpak shows the host's `/usr` (with `--filesystem=host-os`).
pub const FLATPAK_HOST_ROOT: &str = "/run/host";

/// `/run/host/usr/lib64/x.so` -> `/usr/lib64/x.so`; anything else unchanged.
pub fn to_host_arg(a: &str) -> String {
    match a.strip_prefix(FLATPAK_HOST_ROOT) {
        Some(rest) if rest.starts_with('/') => rest.to_string(),
        _ => a.to_string(),
    }
}

impl CommandRunner for HostRunner {
    fn run(&self, program: &str, args: &[&str]) -> Option<CmdOutput> {
        let out = Command::new("flatpak-spawn")
            .arg("--host")
            .arg("--env=LC_ALL=C")
            .arg(program)
            .args(args.iter().map(|a| to_host_arg(a)))
            .output()
            .ok()?;
        // flatpak-spawn reports a program that can't be started as status 127
        // (like a shell): treat it as "not installed", as SystemRunner does.
        if out.status.code() == Some(127) && out.stdout.is_empty() {
            return None;
        }
        Some(CmdOutput {
            status: out.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

/// Canned responses keyed by `"program arg1 arg2 ..."`. Unknown commands
/// behave as "not installed".
#[derive(Default)]
pub struct FakeRunner {
    pub responses: HashMap<String, CmdOutput>,
}

impl FakeRunner {
    pub fn with(mut self, cmdline: &str, stdout: &str) -> Self {
        self.responses.insert(
            cmdline.to_string(),
            CmdOutput { status: 0, stdout: stdout.to_string(), stderr: String::new() },
        );
        self
    }
    pub fn failing(mut self, cmdline: &str, status: i32) -> Self {
        self.responses.insert(cmdline.to_string(), CmdOutput { status, ..Default::default() });
        self
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, program: &str, args: &[&str]) -> Option<CmdOutput> {
        let key = std::iter::once(program).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
        self.responses.get(&key).cloned()
    }
}

pub struct Ctx {
    /// The user's home directory.
    pub home: PathBuf,
    /// Prefix for absolute system paths (`/` in real use, a fixture dir in tests).
    pub root: PathBuf,
    /// XDG_DATA_HOME as the apps see it.
    pub data_home: PathBuf,
    /// XDG_CONFIG_HOME as the apps see it.
    pub config_home: PathBuf,
    /// XDG_CACHE_HOME - the only place the doctor writes (AppImage extracts).
    pub cache_home: PathBuf,
    /// Directories searched for native binaries.
    pub path_dirs: Vec<PathBuf>,
    pub runner: Box<dyn CommandRunner>,
    /// Allow running the Lensfun probe (loads foreign shared libraries in a
    /// child process). Off in unit tests.
    pub allow_probe: bool,
    /// Executable that understands the hidden `__probe` argument.
    pub probe_exe: Option<PathBuf>,
    /// Running inside the Flatpak sandbox: system paths are read under
    /// `/run/host`, tools and the probe run on the host.
    pub sandboxed: bool,
}

/// True inside a Flatpak sandbox.
pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// `app-path=` from `/.flatpak-info`: where the host sees our `/app`.
fn flatpak_app_path(info: &str) -> Option<PathBuf> {
    info.lines().find_map(|l| l.strip_prefix("app-path=")).map(|v| PathBuf::from(v.trim())).filter(|p| p.is_absolute())
}

/// The user's real XDG folder inside the sandbox. Flatpak points
/// `$XDG_CONFIG_HOME` & co. at `~/.var/app/<id>/`; the apps we manage read
/// the real ones, which Flatpak passes on as `$HOST_XDG_*` when they're set.
fn host_xdg(home: &Path, host_value: Option<std::ffi::OsString>, default: &str) -> PathBuf {
    host_value.map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(default))
}

/// Host `$PATH` dirs as seen from the sandbox: home dirs as they are, system
/// dirs under `/run/host`.
fn host_path_dirs(home: &Path, host_path: &str) -> Vec<PathBuf> {
    std::env::split_paths(host_path)
        .filter(|d| d.is_absolute())
        .map(|d| if d.starts_with(home) { d } else { Path::new(FLATPAK_HOST_ROOT).join(d.strip_prefix("/").unwrap_or(&d)) })
        .collect()
}

impl Ctx {
    pub fn from_env() -> Ctx {
        if in_flatpak() {
            return Ctx::flatpak();
        }
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        let xdg = |var: &str, default: &str| {
            std::env::var_os(var)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(default))
        };
        let path_dirs = std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).collect())
            .unwrap_or_else(|| vec![PathBuf::from("/usr/bin"), PathBuf::from("/usr/local/bin")]);
        Ctx {
            data_home: xdg("XDG_DATA_HOME", ".local/share"),
            config_home: xdg("XDG_CONFIG_HOME", ".config"),
            cache_home: xdg("XDG_CACHE_HOME", ".cache"),
            home,
            root: PathBuf::from("/"),
            path_dirs,
            runner: Box::new(SystemRunner),
            allow_probe: true,
            probe_exe: std::env::current_exe().ok(),
            sandboxed: false,
        }
    }

    /// Inside the Flatpak: the host as the apps see it.
    fn flatpak() -> Ctx {
        use std::sync::OnceLock;
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
        // The host's $PATH, asked once per run.
        static HOST_PATH: OnceLock<String> = OnceLock::new();
        let host_path = HOST_PATH.get_or_init(|| {
            HostRunner.run("printenv", &["PATH"]).filter(|o| o.ok()).map(|o| o.stdout.trim().to_string()).unwrap_or_else(|| "/usr/local/bin:/usr/bin".into())
        });
        let info = std::fs::read_to_string("/.flatpak-info").unwrap_or_default();
        Ctx {
            data_home: host_xdg(&home, std::env::var_os("HOST_XDG_DATA_HOME"), ".local/share"),
            config_home: host_xdg(&home, std::env::var_os("HOST_XDG_CONFIG_HOME"), ".config"),
            cache_home: host_xdg(&home, std::env::var_os("HOST_XDG_CACHE_HOME"), ".cache"),
            path_dirs: host_path_dirs(&home, host_path),
            home,
            root: PathBuf::from(FLATPAK_HOST_ROOT),
            runner: Box::new(HostRunner),
            allow_probe: true,
            // The probe runs on the host, so it must be our plain CLI binary
            // (it needs only libc), as the host sees it.
            probe_exe: flatpak_app_path(&info).map(|a| a.join("bin/lensfun-manager")),
            sandboxed: true,
        }
    }

    /// A context rooted entirely inside `dir` (tests).
    pub fn fixture(dir: &Path, runner: FakeRunner) -> Ctx {
        let home = dir.join("home/user");
        Ctx {
            data_home: home.join(".local/share"),
            config_home: home.join(".config"),
            cache_home: home.join(".cache"),
            home,
            root: dir.to_path_buf(),
            path_dirs: vec![dir.join("usr/bin")],
            runner: Box::new(runner),
            allow_probe: false,
            probe_exe: None,
            sandboxed: false,
        }
    }

    /// Map an absolute system path into the sysroot.
    pub fn sys(&self, abs: &str) -> PathBuf {
        // Flatpak shows the host's /usr under /run/host, but your home and
        // the granted folders under /var at their own path.
        if self.sandboxed && (abs.starts_with("/var/") || Path::new(abs).starts_with(&self.home)) {
            return PathBuf::from(abs);
        }
        self.root.join(abs.trim_start_matches('/'))
    }

    /// Inverse of `sys`, for display: show paths as the apps see them.
    pub fn display(&self, p: &Path) -> String {
        if self.root != Path::new("/") {
            if let Ok(rel) = p.strip_prefix(&self.root) {
                return format!("/{}", rel.display());
            }
        }
        p.display().to_string()
    }

    pub fn run(&self, program: &str, args: &[&str]) -> Option<CmdOutput> {
        self.runner.run(program, args)
    }

    pub fn which(&self, name: &str) -> Option<PathBuf> {
        self.path_dirs.iter().map(|d| d.join(name)).find(|p| p.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_paths_point_at_the_host() {
        let home = Path::new("/home/u");
        assert_eq!(to_host_arg("/run/host/usr/lib64/liblensfun.so.1"), "/usr/lib64/liblensfun.so.1");
        assert_eq!(to_host_arg("/run/hostile"), "/run/hostile");
        assert_eq!(to_host_arg("/home/u/a.dng"), "/home/u/a.dng");
        assert_eq!(host_xdg(home, None, ".config"), PathBuf::from("/home/u/.config"));
        assert_eq!(host_xdg(home, Some("/x/cfg".into()), ".config"), PathBuf::from("/x/cfg"));
        assert_eq!(host_xdg(home, Some("rel".into()), ".config"), PathBuf::from("/home/u/.config"));
        assert_eq!(
            host_path_dirs(home, "/home/u/.local/bin:/usr/local/bin:/usr/bin:rel"),
            vec![PathBuf::from("/home/u/.local/bin"), PathBuf::from("/run/host/usr/local/bin"), PathBuf::from("/run/host/usr/bin")]
        );
        let info = "[Application]\nname=x\n\n[Instance]\napp-path=/home/u/.local/share/flatpak/app/x/current/active/files\n";
        assert_eq!(flatpak_app_path(info), Some(PathBuf::from("/home/u/.local/share/flatpak/app/x/current/active/files")));
    }
}
