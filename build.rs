//! Embeds Kept's icon and version details in kept.exe on Windows, for Explorer, the taskbar,
//! Task Manager and the Startup apps list.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/kept.ico");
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
