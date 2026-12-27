use std::path::PathBuf;
use std::process::ExitCode;

use tt_installer::bundle::pack_directory_into_sfx;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut source: Option<PathBuf> = None;
    let mut stub: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut version = "1.0.0".to_string();

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--source" if i + 1 < args.len() => {
                source = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--stub" if i + 1 < args.len() => {
                stub = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--output" if i + 1 < args.len() => {
                output = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--version" if i + 1 < args.len() => {
                version = args[i + 1].clone();
                i += 2;
            }
            _ => i += 1,
        }
    }

    let (Some(src), Some(st), Some(out)) = (source, stub, output) else {
        eprintln!(
            "Użycie: tt-packager --source <dir> --stub <exe> --output <exe> [--version 1.0.0]"
        );
        return ExitCode::from(2);
    };

    match pack_directory_into_sfx(&src, &st, &out, &version) {
        Ok(stats) => {
            let mb_raw = stats.total_raw_bytes as f64 / (1024.0 * 1024.0);
            let mb_out = stats.final_exe_bytes as f64 / (1024.0 * 1024.0);
            println!(
                "[tt-packager] Spakowano {} plików ({:.2} MB -> {:.2} MB EXE): {}",
                stats.files_count,
                mb_raw,
                mb_out,
                out.display()
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("[tt-packager] Błąd: {err}");
            ExitCode::from(1)
        }
    }
}
