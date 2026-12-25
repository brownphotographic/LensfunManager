//! Read-only access to type-2 AppImages without running them: the squashfs
//! payload starts right after the ELF section-header table.

use crate::ctx::Ctx;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Byte offset of the squashfs image (`e_shoff + e_shentsize * e_shnum`),
/// verified by the `hsqs` magic.
pub fn squashfs_offset(path: &Path) -> Option<u64> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = [0u8; 64];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"\x7fELF" || h[4] != 2 || h[5] != 1 {
        return None; // only ELF64 little-endian
    }
    let shoff = u64::from_le_bytes(h[0x28..0x30].try_into().ok()?);
    let shentsize = u16::from_le_bytes(h[0x3A..0x3C].try_into().ok()?) as u64;
    let shnum = u16::from_le_bytes(h[0x3C..0x3E].try_into().ok()?) as u64;
    let off = shoff + shentsize * shnum;
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic).ok()?;
    (&magic == b"hsqs").then_some(off)
}

pub struct AppImage {
    pub path: PathBuf,
    pub offset: u64,
    /// Paths inside the image, without the `squashfs-root/` prefix.
    pub entries: Vec<String>,
}

impl AppImage {
    pub fn open(ctx: &Ctx, path: &Path) -> Result<AppImage, String> {
        let offset = squashfs_offset(path).ok_or("not a type-2 AppImage (no squashfs payload found)")?;
        let p = path.to_string_lossy();
        let off = offset.to_string();
        let out = ctx
            .run("unsquashfs", &["-o", &off, "-l", &p])
            .ok_or("`unsquashfs` is not installed (package squashfs-tools) - cannot look inside the AppImage")?;
        if !out.ok() {
            return Err(format!("unsquashfs -l failed: {}", out.stderr.trim()));
        }
        let entries = out
            .stdout
            .lines()
            .filter_map(|l| l.strip_prefix("squashfs-root/"))
            .map(str::to_string)
            .collect();
        Ok(AppImage { path: path.to_path_buf(), offset, entries })
    }

    pub fn has(&self, entry: &str) -> bool {
        self.entries.iter().any(|e| e == entry)
    }

    pub fn find(&self, pred: impl Fn(&str) -> bool) -> Vec<&str> {
        self.entries.iter().map(String::as_str).filter(|e| pred(e)).collect()
    }

    pub fn cat(&self, ctx: &Ctx, entry: &str) -> Option<String> {
        let off = self.offset.to_string();
        let p = self.path.to_string_lossy();
        let out = ctx.run("unsquashfs", &["-o", &off, "-cat", &p, entry])?;
        out.ok().then_some(out.stdout)
    }

    /// Cache dir for this exact file (name + size + mtime), under
    /// `$XDG_CACHE_HOME/lensfun-manager/appimage/`.
    pub fn cache_dir(&self, ctx: &Ctx) -> PathBuf {
        let meta = std::fs::metadata(&self.path).ok();
        let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mtime = meta
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        ctx.cache_home.join("lensfun-manager/appimage").join(format!("{name}-{size}-{mtime}"))
    }

    /// Extract `entries` (files or directories) into the cache; returns the
    /// cache root. Skips work when already extracted.
    pub fn extract(&self, ctx: &Ctx, entries: &[&str]) -> Result<PathBuf, String> {
        let dir = self.cache_dir(ctx);
        let marker = dir.join(".complete");
        if marker.exists() {
            return Ok(dir);
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create cache dir: {e}"))?;
        let off = self.offset.to_string();
        let p = self.path.to_string_lossy().into_owned();
        let d = dir.to_string_lossy().into_owned();
        let mut args = vec!["-q", "-f", "-n", "-o", &off, "-d", &d, &p];
        args.extend_from_slice(entries);
        let out = ctx.run("unsquashfs", &args).ok_or("`unsquashfs` is not installed")?;
        if !out.ok() {
            return Err(format!("unsquashfs extract failed: {}", out.stderr.trim()));
        }
        let _ = std::fs::write(&marker, "");
        Ok(dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_elf() {
        let t = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(t.path(), b"#!/bin/sh\necho hi\n").unwrap();
        assert_eq!(squashfs_offset(t.path()), None);
    }

    #[test]
    fn finds_payload_after_section_headers() {
        let mut img = vec![0u8; 256];
        img[..4].copy_from_slice(b"\x7fELF");
        img[4] = 2;
        img[5] = 1;
        img[0x28..0x30].copy_from_slice(&64u64.to_le_bytes());
        img[0x3A..0x3C].copy_from_slice(&64u16.to_le_bytes());
        img[0x3C..0x3E].copy_from_slice(&2u16.to_le_bytes());
        img[192..196].copy_from_slice(b"hsqs");
        let t = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(t.path(), &img).unwrap();
        assert_eq!(squashfs_offset(t.path()), Some(192));
    }
}
