// Gives Hotwire.exe its icon and its version (right-click > Properties > Details): writes an
// .ico and a resource script, compiles them with MinGW's windres and links the result in.

use std::path::Path;
use std::process::Command;

include!("src/icon.rs");

/// An .ico with one 32-bit image per size (BGRA rows bottom-up, then an empty AND mask).
fn ico(sizes: &[usize]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&n| {
            let rgba = icon_rgba(n);
            let mask_row = n.div_ceil(32) * 4;
            let mut b = Vec::new();
            for v in [40u32, n as u32, 2 * n as u32] {
                b.extend(v.to_le_bytes());
            }
            b.extend(1u16.to_le_bytes()); // planes
            b.extend(32u16.to_le_bytes()); // bits per pixel
            b.extend(0u32.to_le_bytes()); // no compression
            b.extend(((n * n * 4 + mask_row * n) as u32).to_le_bytes());
            b.extend([0u8; 16]);
            for y in (0..n).rev() {
                for x in 0..n {
                    let i = (y * n + x) * 4;
                    b.extend([rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
                }
            }
            b.extend(vec![0u8; mask_row * n]);
            b
        })
        .collect();
    let mut out = Vec::new();
    out.extend([0u8, 0, 1, 0]);
    out.extend((sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (&n, img) in sizes.iter().zip(&images) {
        let side = if n >= 256 { 0 } else { n as u8 };
        out.extend([side, side, 0, 0]);
        out.extend(1u16.to_le_bytes());
        out.extend(32u16.to_le_bytes());
        out.extend((img.len() as u32).to_le_bytes());
        out.extend((offset as u32).to_le_bytes());
        offset += img.len();
    }
    for img in images {
        out.extend(img);
    }
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::env::var("OUT_DIR").unwrap();
    let out = Path::new(&out);
    std::fs::write(out.join("hotwire.ico"), ico(&[16, 20, 24, 32, 40, 48, 64, 256])).unwrap();

    let v = |k: &str| std::env::var(k).unwrap();
    let version = v("CARGO_PKG_VERSION");
    let numbers = format!("{},{},{},0", v("CARGO_PKG_VERSION_MAJOR"), v("CARGO_PKG_VERSION_MINOR"), v("CARGO_PKG_VERSION_PATCH"));
    let rc = format!(
        r#"1 ICON "hotwire.ico"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Videoscheat13"
      VALUE "FileDescription", "Hotwire: launcher for LARP"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "Hotwire"
      VALUE "LegalCopyright", "Copyright (c) 2026 Videoscheat13. MIT License."
      VALUE "OriginalFilename", "Hotwire.exe"
      VALUE "ProductName", "Hotwire"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    std::fs::write(out.join("hotwire.rc"), rc).unwrap();

    let obj = out.join("hotwire-res.o");
    let status = Command::new("windres")
        .current_dir(out)
        .args(["--input", "hotwire.rc", "--output-format=coff", "--output"])
        .arg(&obj)
        .status()
        .expect("windres (from MinGW-w64) was not found: put MinGW's bin folder on the PATH, as build.ps1 does");
    assert!(status.success(), "windres failed");
    println!("cargo:rustc-link-arg-bins={}", obj.display());
}
