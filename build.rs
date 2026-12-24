//! Embeds Kept's icon and version details in kept.exe on Windows, for Explorer, the taskbar,
//! Task Manager and the Startup apps list, and bundles the browser extension and the built-in
//! plugins so that kept.exe on its own can install all of Kept.

use std::path::{Path, PathBuf};

/// Every file under `dir`, as paths relative to the crate.
fn files(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let path = e.path();
        let rel = format!("{rel}/{name}");
        if path.is_dir() {
            files(&path, &rel, out);
        } else {
            out.push((rel, path));
        }
    }
}

/// `bundle.rs`: `pub static FILES: &[(&str, &[u8])]` with the extension and plugins.
fn bundle() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut list = Vec::new();
    for dir in ["extension", "plugins"] {
        println!("cargo:rerun-if-changed={dir}");
        files(&root.join(dir), dir, &mut list);
    }
    let mut src = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (rel, path) in &list {
        println!("cargo:rerun-if-changed={}", path.display());
        src += &format!("    ({rel:?}, include_bytes!({:?})),\n", path.to_string_lossy());
    }
    src += "];\n";
    std::fs::write(PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("bundle.rs"), src).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=assets/kept.ico");
    bundle();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let mut parts = version.split(['.', '-']).map(|p| p.parse::<u16>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    let numeric = format!("{},{},{},0", next(), next(), next());
    let icon = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets").join("kept.ico");
    let icon = icon.to_string_lossy().replace('\\', "\\\\");
    let rc = format!(
        r#"#include <winver.h>
1 ICON "{icon}"
VS_VERSION_INFO VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS VOS_NT_WINDOWS32
FILETYPE VFT_APP
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Kept"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "kept"
      VALUE "OriginalFilename", "kept.exe"
      VALUE "ProductName", "Kept"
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
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("kept.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_optional().unwrap();
}
