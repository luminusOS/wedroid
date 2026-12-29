use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::{Arch, ImageError};

const DISK: &str = "super_disk.qcow2";

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Storage {
    #[default]
    Virtio,
    Nvme,
}

#[derive(Deserialize)]
struct Manifest {
    version: u32,
    arch: Arch,
    machine: String,
    #[serde(default)]
    storage: Storage,
}

#[derive(Debug)]
pub struct ImportedPackage {
    dir: TempDir,
    pub arch: Arch,
    pub nvme: bool,
    pub cmdline: String,
}

impl ImportedPackage {
    pub fn disk(&self) -> PathBuf {
        self.dir.path().join(DISK)
    }

    pub fn keep(self) {
        let _ = self.dir.keep();
    }
}

fn invalid(reason: impl Into<String>) -> ImageError {
    ImageError::Package(reason.into())
}

fn input(dir: &Path, name: &str, limit: u64) -> Result<File, ImageError> {
    let path = dir.join(name);
    let meta = path
        .symlink_metadata()
        .map_err(|e| invalid(format!("{name}: {e}")))?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return Err(invalid(format!("invalid file or size: {name}")));
    }
    Ok(File::open(path)?)
}

fn copy_verified(
    src: &Path,
    dest: &Path,
    sums: &mut HashMap<&str, &str>,
    name: &str,
    limit: u64,
) -> Result<(), ImageError> {
    let hash = sums
        .remove(name)
        .ok_or_else(|| invalid(format!("missing checksum for {name}")))?;
    let mut source = input(src, name, limit)?.take(limit + 1);
    let mut out = File::create_new(dest.join(name))?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
        out.write_all(&buffer[..n])?;
    }
    if source.limit() == 0 || !hex::encode(digest.finalize()).eq_ignore_ascii_case(hash) {
        return Err(invalid(format!("checksum mismatch for {name}")));
    }
    Ok(())
}

fn check_headers(dir: &Path) -> Result<(), ImageError> {
    let mut disk = [0; 104];
    File::open(dir.join(DISK))?.read_exact(&mut disk)?;
    // A package must never resolve a backing file or external data file on the host.
    if &disk[..8] != b"QFI\xfb\0\0\0\x03" || disk[8..20] != [0; 12] || disk[79] & 4 != 0 {
        return Err(invalid("expected a standalone QCOW2 v3 disk"));
    }
    let mut kernel = [0; 0x238];
    File::open(dir.join("kernel"))?.read_exact(&mut kernel)?;
    if &kernel[0x202..0x206] != b"HdrS"
        || u16::from_le_bytes([kernel[0x206], kernel[0x207]]) < 0x20c
        || kernel[0x236] & 1 == 0
    {
        return Err(invalid("expected an x86_64 kernel"));
    }
    Ok(())
}

fn read_manifest(dir: &Path) -> Result<Manifest, ImageError> {
    let manifest: Manifest = serde_json::from_reader(input(dir, "manifest.json", 4096)?.take(4097))
        .map_err(|e| invalid(format!("manifest.json: {e}")))?;
    match (manifest.version, manifest.arch, manifest.machine.as_str()) {
        (1, Arch::X86_64, "q35") => Ok(manifest),
        _ => Err(invalid(
            "WeDroid requires an x86_64 package for q35 (version 1)",
        )),
    }
}

pub fn package_arch(dir: &Path) -> Result<Arch, ImageError> {
    Ok(read_manifest(dir)?.arch)
}

/// Verify an extracted direct-boot package and stage a writable copy for a new device.
pub fn import_package(src: &Path, disks: &Path) -> Result<ImportedPackage, ImageError> {
    let mut contents = String::new();
    input(src, "SHA256SUMS", 4096)?
        .take(4097)
        .read_to_string(&mut contents)?;
    let mut sums = HashMap::new();
    for line in contents.lines() {
        let (hash, name) = line
            .split_once("  ")
            .ok_or_else(|| invalid("invalid SHA256SUMS"))?;
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || sums.insert(name, hash).is_some()
        {
            return Err(invalid("invalid or duplicate checksum"));
        }
    }
    fs::create_dir_all(disks)?;
    let dir = tempfile::Builder::new()
        .prefix("device-")
        .tempdir_in(disks)?;
    let dest = dir.path();
    copy_verified(src, dest, &mut sums, "manifest.json", 4096)?;
    let manifest = read_manifest(dest)?;
    copy_verified(src, dest, &mut sums, "cmdline", 4096)?;
    let cmdline = fs::read_to_string(dest.join("cmdline"))?.trim().to_owned();
    if cmdline.is_empty() || cmdline.chars().any(char::is_control) {
        return Err(invalid("expected a single kernel command line"));
    }
    copy_verified(src, dest, &mut sums, "kernel", 128 << 20)?;
    copy_verified(src, dest, &mut sums, "initrd", 256 << 20)?;
    copy_verified(src, dest, &mut sums, DISK, 33 << 30)?;
    if !sums.is_empty() {
        return Err(invalid("unexpected checksum entries"));
    }
    check_headers(dest)?;
    Ok(ImportedPackage {
        dir,
        arch: manifest.arch,
        nvme: matches!(manifest.storage, Storage::Nvme),
        cmdline,
    })
}
