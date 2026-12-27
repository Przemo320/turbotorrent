use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=resources/installer.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-changed=../../assets/app_icon.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_dir = manifest_dir.join("resources");
    let rc_file = rc_dir.join("installer.rc");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());

    if let Some(rc_exe) = find_exe("rc.exe") {
        let res_file = out_dir.join("installer.res");
        let status = Command::new(rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_file)
            .arg(&rc_file)
            .status();
        if status.is_ok_and(|s| s.success()) && res_file.exists() {
            println!("cargo:rustc-link-arg-bin=tt-setup={}", res_file.display());
            println!("cargo:rustc-link-arg-bin=tt-portable={}", res_file.display());
            return;
        }
    }

    if let Some(windres) =
        find_exe("windres.exe").or_else(|| find_exe("x86_64-w64-mingw32-windres"))
    {
        let res_obj = out_dir.join("installer.res.o");
        let status = Command::new(windres)
            .arg("--include-dir")
            .arg(&rc_dir)
            .arg("-i")
            .arg(&rc_file)
            .arg("-o")
            .arg(&res_obj)
            .status();
        if status.is_ok_and(|s| s.success()) && res_obj.exists() {
            println!("cargo:rustc-link-arg-bin=tt-setup={}", res_obj.display());
            println!("cargo:rustc-link-arg-bin=tt-portable={}", res_obj.display());
        }
    }
}

fn find_exe(name: &str) -> Option<PathBuf> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join(name);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    if name == "rc.exe" {
        let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
        if let Ok(entries) = std::fs::read_dir(kits_bin) {
            let mut versions: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|x| x.path()))
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            versions.reverse();
            for v in versions {
                let cand = v.join("x64").join("rc.exe");
                if cand.exists() {
                    return Some(cand);
                }
            }
        }
    }
    None
}
