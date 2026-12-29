use std::fs;
use std::path::Path;
use wedroid_images::{
    file_sha256, import_package, install_package_archive, package_info, verify_package_dir, Arch,
};

fn fixture(dir: &Path) {
    let mut kernel = [0u8; 1024];
    kernel[0x202..0x208].copy_from_slice(b"HdrS\x0c\x02");
    kernel[0x236] = 1;
    let manifest = r#"{"version":1,"arch":"x86_64","machine":"q35"}"#;
    let mut disk = [0u8; 104];
    disk[..8].copy_from_slice(b"QFI\xfb\0\0\0\x03");
    fs::write(dir.join("super_disk.qcow2"), disk).unwrap();
    fs::write(dir.join("kernel"), kernel).unwrap();
    fs::write(dir.join("initrd"), b"ramdisk").unwrap();
    fs::write(dir.join("cmdline"), "console=tty0\n").unwrap();
    fs::write(dir.join("manifest.json"), manifest).unwrap();
    checksums(dir);
}

fn checksums(dir: &Path) {
    let mut sums = String::new();
    for file in fs::read_dir(dir).unwrap().flatten() {
        let name = file.file_name().into_string().unwrap();
        if name != "SHA256SUMS" {
            sums += &format!("{}  {name}\n", file_sha256(&file.path()).unwrap());
        }
    }
    fs::write(dir.join("SHA256SUMS"), sums).unwrap();
}

#[test]
fn imports_private_copies_for_native_packages() {
    let dest = tempfile::tempdir().unwrap();
    let src = tempfile::tempdir().unwrap();
    fixture(src.path());
    let package = import_package(src.path(), dest.path()).unwrap();
    assert_eq!(package.arch, Arch::X86_64);
    assert!(!package.nvme);
    assert_eq!(package.cmdline, "console=tty0");
    let disk = package.disk();
    package.keep();
    assert!(disk.starts_with(dest.path()));
    fs::write(&disk, b"guest changes").unwrap();
    assert_ne!(
        fs::read(src.path().join("super_disk.qcow2")).unwrap(),
        b"guest changes"
    );
}

#[test]
fn verifies_an_extracted_package_in_place() {
    let src = tempfile::tempdir().unwrap();
    fixture(src.path());
    let info = verify_package_dir(src.path()).unwrap();
    assert_eq!(info.cmdline, "console=tty0");
    assert!(!info.nvme);
    assert_eq!(package_info(src.path()).unwrap(), info);
    fs::write(src.path().join("initrd"), "tampered").unwrap();
    assert!(verify_package_dir(src.path()).is_err());
}

#[test]
fn installs_a_verified_release_archive() {
    let src = tempfile::tempdir().unwrap();
    fixture(src.path());
    let archive_dir = tempfile::tempdir().unwrap();
    let archive = archive_dir.path().join("demo.tar.gz");
    let encoder = flate2::write::GzEncoder::new(
        fs::File::create(&archive).unwrap(),
        flate2::Compression::fast(),
    );
    let mut builder = tar::Builder::new(encoder);
    builder.append_dir_all("demo", src.path()).unwrap();
    builder.into_inner().unwrap().finish().unwrap();

    let dest = tempfile::tempdir().unwrap();
    let info = install_package_archive(&archive, dest.path(), "demo").unwrap();
    assert_eq!(info.dir, dest.path().join("demo"));
    assert_eq!(info.cmdline, "console=tty0");
    assert!(info.disk().is_file());
    assert!(verify_package_dir(&info.dir).is_ok());

    let bad_dir = tempfile::tempdir().unwrap();
    let bad_archive = bad_dir.path().join("bad.tar.gz");
    let encoder = flate2::write::GzEncoder::new(
        fs::File::create(&bad_archive).unwrap(),
        flate2::Compression::fast(),
    );
    let mut builder = tar::Builder::new(encoder);
    builder.append_dir_all("demo", src.path()).unwrap();
    let mut header = tar::Header::new_gnu();
    header.set_size(4);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "demo/extra.txt", &b"evil"[..])
        .unwrap();
    builder.into_inner().unwrap().finish().unwrap();
    let bad_dest = tempfile::tempdir().unwrap();
    assert!(install_package_archive(&bad_archive, bad_dest.path(), "demo").is_err());
    assert!(!bad_dest.path().join("demo").exists());
}

#[test]
fn preview_rejects_non_native_images_before_copying() {
    let src = tempfile::tempdir().unwrap();
    fs::write(
        src.path().join("manifest.json"),
        r#"{"version":1,"arch":"arm64","machine":"virt"}"#,
    )
    .unwrap();
    assert!(wedroid_images::package_arch(src.path()).is_err());
}

#[test]
fn nvme_is_explicit_and_unknown_controllers_are_rejected() {
    let src = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    fixture(src.path());
    let manifest = src.path().join("manifest.json");
    fs::write(
        &manifest,
        r#"{"version":1,"arch":"x86_64","machine":"q35","storage":"nvme"}"#,
    )
    .unwrap();
    checksums(src.path());
    assert!(import_package(src.path(), dest.path()).unwrap().nvme);
    fs::write(
        &manifest,
        r#"{"version":1,"arch":"x86_64","machine":"q35","storage":"other"}"#,
    )
    .unwrap();
    checksums(src.path());
    assert!(import_package(src.path(), dest.path()).is_err());
}

#[test]
fn rejects_bad_inputs_and_discards_partial_imports() {
    let dest = tempfile::tempdir().unwrap();
    for defect in [
        "checksum",
        "symlink",
        "arch",
        "backing",
        "external",
        "missing",
        "path",
        "command",
        "machine",
        "version",
        "duplicate",
        "32-bit",
    ] {
        let src = tempfile::tempdir().unwrap();
        let root = src.path();
        fixture(root);
        match defect {
            "checksum" => fs::write(root.join("initrd"), "tampered").unwrap(),
            "symlink" => {
                fs::remove_file(root.join("kernel")).unwrap();
                std::os::unix::fs::symlink("initrd", root.join("kernel")).unwrap();
            }
            "arch" => fs::write(root.join("kernel"), [1; 1024]).unwrap(),
            "machine" => fs::write(
                root.join("manifest.json"),
                r#"{"version":1,"arch":"x86_64","machine":"virt"}"#,
            )
            .unwrap(),
            "version" => fs::write(
                root.join("manifest.json"),
                r#"{"version":2,"arch":"x86_64","machine":"q35"}"#,
            )
            .unwrap(),
            "32-bit" => {
                let path = root.join("kernel");
                let mut kernel = fs::read(&path).unwrap();
                kernel[0x236] = 0;
                fs::write(path, kernel).unwrap();
            }
            "duplicate" => {
                let file = root.join("SHA256SUMS");
                let sums = fs::read_to_string(&file).unwrap();
                fs::write(file, sums.repeat(2)).unwrap();
            }
            "missing" => fs::remove_file(root.join("initrd")).unwrap(),
            "path" => fs::write(root.join("SHA256SUMS"), "0  ../kernel\n").unwrap(),
            "command" => fs::write(root.join("cmdline"), "one\ntwo").unwrap(),
            _ => {
                let path = root.join("super_disk.qcow2");
                let mut bytes = fs::read(&path).unwrap();
                if defect == "backing" {
                    bytes[15] = 1
                } else {
                    bytes[79] = 4
                }
                fs::write(path, bytes).unwrap();
            }
        }
        if !matches!(defect, "checksum" | "path" | "duplicate") {
            checksums(root);
        }
        assert!(import_package(root, dest.path()).is_err(), "{defect}");
        assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 0);
    }
}
