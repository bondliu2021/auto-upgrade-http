use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".into()));
    let target_os = std::env::var("TARGET").unwrap_or_default();
    if !target_os.contains("windows") {
        return;
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let app_icon = manifest.join("assets").join("app.ico");
    let icon = if app_icon.is_file() { app_icon } else { manifest.join("assets").join("icon.ico") };
    let rc_path = out_dir.join("app.rc");
    let obj_path = out_dir.join("app_res.o");
    let rc = format!(
        "1 ICON \"{}\"\n\
1 VERSIONINFO\n\
FILEVERSION 1,0,0,0\n\
PRODUCTVERSION 1,0,0,0\n\
FILEOS 0x40004\n\
FILETYPE 0x1\n\
BEGIN\n\
 BLOCK \"StringFileInfo\"\n\
 BEGIN\n\
  BLOCK \"040904B0\"\n\
  BEGIN\n\
   VALUE \"FileDescription\", \"W11 Auto Upgrade\"\n\
   VALUE \"FileVersion\", \"1.0.0.0\"\n\
   VALUE \"ProductName\", \"W11Upgrade\"\n\
   VALUE \"ProductVersion\", \"1.0.0.0\"\n\
  END\n\
 END\n\
 BLOCK \"VarFileInfo\"\n\
 BEGIN\n\
  VALUE \"Translation\", 0x409, 1200\n\
 END\n\
END\n",
        icon.to_string_lossy().replace('\\', "\\\\")
    );
    if std::fs::write(&rc_path, rc).is_err() {
        return;
    }
    let windres = if Command::new("windres").arg("--version").output().is_ok() {
        "windres"
    } else {
        "x86_64-w64-mingw32-windres"
    };
    let status = Command::new(windres)
        .arg("-i")
        .arg(&rc_path)
        .arg("-o")
        .arg(&obj_path)
        .arg("-O")
        .arg("coff")
        .status();
    match status {
        Ok(s) if s.success() && obj_path.exists() => {
            println!("cargo:rustc-link-arg={}", obj_path.display());
        }
        _ => {
            // 资源编译失败不应阻断构建；exe 仍可在运行时设置窗口图标
            println!("cargo:warning=windres 资源编译失败，exe 图标未嵌入");
        }
    }
}
