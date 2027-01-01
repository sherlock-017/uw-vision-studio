//! Generate a small wave icon for the window and Windows shell, without a
//! build-time dependency on graphics libraries.
use std::fs;
use std::path::{Path, PathBuf};
fn pixel(x: f32, y: f32) -> [u8; 4] {
    let radius = ((x - 0.5).abs() - 0.237)
        .max(0.)
        .hypot(((y - 0.5).abs() - 0.237).max(0.));
    if radius > 0.245 {
        return [0; 4];
    }
    let u = ((x - 0.155) / 0.69).clamp(0., 1.);
    let dx = x - (0.155 + 0.69 * u);
    let line = 0.395 + 0.075 * (u * std::f32::consts::TAU).sin();
    if dx.hypot(y - line) < 0.044 {
        [255; 4]
    } else if dx.hypot(y - line - 0.21) < 0.044 {
        [138, 225, 255, 255]
    } else {
        [36, 103, 207, 255]
    }
}
fn rgba(n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let mut s = [0u32; 4];
            for i in 0..16 {
                let p = pixel(
                    ((x * 4 + i % 4) as f32 + 0.5) / (n as f32 * 4.),
                    ((y * 4 + i / 4) as f32 + 0.5) / (n as f32 * 4.),
                );
                for k in 0..4 {
                    s[k] += u32::from(p[k]);
                }
            }
            bytes.extend(s.map(|v| (v / 16) as u8));
        }
    }
    bytes
}
fn icon(dst: &Path) {
    let mut out = vec![0, 0, 1, 0, 4, 0];
    let mut sections = vec![];
    for size in [16, 32, 64, 128] {
        let mut data = Vec::new();
        let width = size as u32;
        let mask_stride = width.div_ceil(32) * 4;
        for v in [
            40,
            width,
            width * 2,
            0x00200001u32,
            0,
            width * width * 4,
            0,
            0,
            0,
            0,
        ] {
            data.extend(v.to_le_bytes());
        }
        let px = rgba(size);
        for row in px.chunks_exact(size * 4).rev() {
            for p in row.as_chunks::<4>().0 {
                data.extend([p[2], p[1], p[0], p[3]]);
            }
        }
        data.resize(data.len() + (mask_stride * width) as usize, 0);
        out.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((70 + sections.len() as u32).to_le_bytes());
        sections.extend(data);
    }
    out.extend(sections);
    fs::write(dst, out).unwrap();
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    fs::write(dir.join("uw.rgba"), rgba(64)).unwrap();
    if std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default() != "msvc" {
        return;
    }
    icon(&dir.join("uw.ico"));
    let version = env!("CARGO_PKG_VERSION");
    let digits = version.replace('.', ",");
    let res = format!(
        r#"1 ICON "uw.ico"
1 VERSIONINFO
 FILEVERSION {digits},0
 PRODUCTVERSION {digits},0
 FILEFLAGSMASK 0x3fL
 FILEFLAGS 0x0L
 FILEOS 0x40004L
 FILETYPE 0x1L
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
   BLOCK "040904B0"
   BEGIN
     VALUE "FileDescription", "UW Vision Studio\0"
     VALUE "FileVersion", "{version}\0"
     VALUE "InternalName", "uw-vision-studio\0"
     VALUE "OriginalFilename", "UW-Vision-Studio.exe\0"
     VALUE "ProductName", "UW Vision Studio\0"
     VALUE "ProductVersion", "{version}\0"
   END
 END
 BLOCK "VarFileInfo"
 BEGIN
   VALUE "Translation", 0x0409, 1200
 END
END
"#
    );
    fs::write(dir.join("uw.rc"), res).unwrap();
    let base = PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap_or_default())
        .join("Windows Kits/10/bin");
    let rc = fs::read_dir(base)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("x64/rc.exe"))
        .filter(|p| p.is_file())
        .max()
        .unwrap_or_else(|| "rc.exe".into());
    if std::process::Command::new(rc)
        .current_dir(&dir)
        .args(["/nologo", "/fo", "uw.res", "uw.rc"])
        .status()
        .is_ok_and(|s| s.success())
    {
        println!("cargo:rustc-link-arg={}", dir.join("uw.res").display());
    }
}
