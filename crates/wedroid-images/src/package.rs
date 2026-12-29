use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use crate::{Arch, ImageError};

const DISK: &str = "super_disk.qcow2";
const PACKAGE_FILES: [&str; 6] = [
    "manifest.json",
    "cmdline",
    "kernel",
    "initrd",
    DISK,
    "SHA256SUMS",
];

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageInfo {
    pub dir: PathBuf,
    pub nvme: bool,
    pub cmdline: String,
}

impl PackageInfo {
    pub fn disk(&self) -> PathBuf {
        self.dir.join(DISK)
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

fn limit_for(name: &str) -> u64 {
    match name {
        "manifest.json" | "cmdline" | "SHA256SUMS" => 4096,
        "kernel" => 128 << 20,
        "initrd" => 256 << 20,
        _ => 33 << 30,
    }
}

fn parse_sums(contents: &str) -> Result<HashMap<&str, &str>, ImageError> {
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
    Ok(sums)
}

fn read_sums(dir: &Path) -> Result<HashMap<String, String>, ImageError> {
    let mut contents = String::new();
    input(dir, "SHA256SUMS", 4096)?
        .take(4097)
        .read_to_string(&mut contents)?;
    let mut sums = HashMap::new();
    for line in contents.lines() {
        let (hash, name) = line
            .split_once("  ")
            .ok_or_else(|| invalid("invalid SHA256SUMS"))?;
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || sums.insert(name.to_owned(), hash.to_owned()).is_some()
        {
            return Err(invalid("invalid or duplicate checksum"));
        }
    }
    Ok(sums)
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

fn verify_file(
    dir: &Path,
    sums: &mut HashMap<String, String>,
    name: &str,
) -> Result<(), ImageError> {
    let hash = sums
        .remove(name)
        .ok_or_else(|| invalid(format!("missing checksum for {name}")))?;
    let limit = limit_for(name);
    let mut source = input(dir, name, limit)?.take(limit + 1);
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = source.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    if source.limit() == 0 || !hex::encode(digest.finalize()).eq_ignore_ascii_case(&hash) {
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

fn read_cmdline(dir: &Path) -> Result<String, ImageError> {
    let mut cmdline = String::new();
    input(dir, "cmdline", 4096)?
        .take(4097)
        .read_to_string(&mut cmdline)?;
    let cmdline = cmdline.trim().to_owned();
    if cmdline.is_empty() || cmdline.chars().any(char::is_control) {
        return Err(invalid("expected a single kernel command line"));
    }
    Ok(cmdline)
}

pub fn package_arch(dir: &Path) -> Result<Arch, ImageError> {
    Ok(read_manifest(dir)?.arch)
}

/// Reads a verified package's metadata without hashing its disk.
pub fn package_info(dir: &Path) -> Result<PackageInfo, ImageError> {
    let manifest = read_manifest(dir)?;
    let cmdline = read_cmdline(dir)?;
    Ok(PackageInfo {
        dir: dir.to_path_buf(),
        nvme: matches!(manifest.storage, Storage::Nvme),
        cmdline,
    })
}

/// Verifies an extracted direct-boot package in place.
pub fn verify_package_dir(dir: &Path) -> Result<PackageInfo, ImageError> {
    let mut sums = read_sums(dir)?;
    verify_file(dir, &mut sums, "manifest.json")?;
    let manifest = read_manifest(dir)?;
    verify_file(dir, &mut sums, "cmdline")?;
    let cmdline = read_cmdline(dir)?;
    verify_file(dir, &mut sums, "kernel")?;
    verify_file(dir, &mut sums, "initrd")?;
    verify_file(dir, &mut sums, DISK)?;
    if !sums.is_empty() {
        return Err(invalid("unexpected checksum entries"));
    }
    check_headers(dir)?;
    Ok(PackageInfo {
        dir: dir.to_path_buf(),
        nvme: matches!(manifest.storage, Storage::Nvme),
        cmdline,
    })
}

/// Verify an extracted direct-boot package and stage a writable copy for a new device.
pub fn import_package(src: &Path, disks: &Path) -> Result<ImportedPackage, ImageError> {
    let mut contents = String::new();
    input(src, "SHA256SUMS", 4096)?
        .take(4097)
        .read_to_string(&mut contents)?;
    let mut sums = parse_sums(&contents)?;
    fs::create_dir_all(disks)?;
    let dir = tempfile::Builder::new()
        .prefix("device-")
        .tempdir_in(disks)?;
    let dest = dir.path();
    copy_verified(src, dest, &mut sums, "manifest.json", 4096)?;
    let manifest = read_manifest(dest)?;
    copy_verified(src, dest, &mut sums, "cmdline", 4096)?;
    let cmdline = read_cmdline(dest)?;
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

/// Extracts a release archive into `images_dir/<id>`, verifies its SHA256SUMS
/// and headers, and replaces any previous install only after verification.
pub fn install_package_archive(
    archive: &Path,
    images_dir: &Path,
    id: &str,
) -> Result<PackageInfo, ImageError> {
    if id.is_empty() || id.contains('/') || id.contains('\\') || id.starts_with('.') {
        return Err(invalid("invalid package id"));
    }
    fs::create_dir_all(images_dir)?;
    let staging = tempfile::Builder::new()
        .prefix(".package-")
        .tempdir_in(images_dir)?;
    let file = File::open(archive)?;
    let decoder = flate2::read::GzDecoder::new(std::io::BufReader::new(file));
    let mut tar = tar::Archive::new(decoder);
    let mut seen = HashSet::new();
    for entry in tar.entries()? {
        let entry = entry?;
        let path = entry.path()?.into_owned();
        let mut components = path.components();
        let Some(Component::Normal(root)) = components.next() else {
            return Err(invalid("unexpected archive path"));
        };
        if root != id {
            return Err(invalid("unexpected archive root"));
        }
        let rest: Vec<_> = components.collect();
        if rest.is_empty() {
            if entry.header().entry_type().is_dir() {
                continue;
            }
            return Err(invalid("unexpected archive entry"));
        }
        let [Component::Normal(name)] = rest.as_slice() else {
            return Err(invalid("unexpected archive entry"));
        };
        let Some(name) = name.to_str() else {
            return Err(invalid("invalid archive entry name"));
        };
        if !PACKAGE_FILES.contains(&name) {
            return Err(invalid(format!("unexpected package file: {name}")));
        }
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            continue;
        }
        if !kind.is_file() {
            return Err(invalid("unsupported archive entry type"));
        }
        if !seen.insert(name.to_owned()) {
            return Err(invalid("duplicate archive entry"));
        }
        let limit = limit_for(name);
        let size = entry.header().size()?;
        if size == 0 || size > limit {
            return Err(invalid(format!("invalid file or size: {name}")));
        }
        let dest = staging.path().join(name);
        let mut out = File::create_new(&dest)?;
        let copied = std::io::copy(&mut entry.take(limit + 1), &mut out)?;
        if copied != size || copied > limit {
            return Err(invalid(format!("invalid file or size: {name}")));
        }
        out.flush()?;
    }
    if seen.len() != PACKAGE_FILES.len() {
        return Err(invalid("incomplete package archive"));
    }
    let info = verify_package_dir(staging.path())?;
    let final_dir = images_dir.join(id);
    if final_dir.exists() {
        fs::remove_dir_all(&final_dir)?;
    }
    let staged = staging.keep();
    if let Err(error) = fs::rename(&staged, &final_dir) {
        let _ = fs::remove_dir_all(&staged);
        return Err(error.into());
    }
    Ok(PackageInfo {
        dir: final_dir,
        ..info
    })
}
