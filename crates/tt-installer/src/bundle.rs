use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

const COMPRESS_ALGORITHM_LZMS: u32 = 5;
const ARCHIVE_MAGIC: &[u8; 8] = b"TTARCH01";
const FOOTER_MAGIC: &[u8; 8] = b"TTBUNDL1";
const FOOTER_SIZE: usize = 48;

#[link(name = "cabinet")]
extern "system" {
    fn CreateCompressor(
        Algorithm: u32,
        AllocationRoutines: *const c_void,
        CompressorHandle: *mut isize,
    ) -> i32;
    fn Compress(
        CompressorHandle: isize,
        UncompressedData: *const u8,
        UncompressedDataSize: usize,
        CompressedBuffer: *mut u8,
        CompressedBufferSize: usize,
        CompressedDataSize: *mut usize,
    ) -> i32;
    fn CloseCompressor(CompressorHandle: isize) -> i32;

    fn CreateDecompressor(
        Algorithm: u32,
        AllocationRoutines: *const c_void,
        DecompressorHandle: *mut isize,
    ) -> i32;
    fn Decompress(
        DecompressorHandle: isize,
        CompressedData: *const u8,
        CompressedDataSize: usize,
        UncompressedBuffer: *mut u8,
        UncompressedBufferSize: usize,
        UncompressedDataSize: *mut usize,
    ) -> i32;
    fn CloseDecompressor(DecompressorHandle: isize) -> i32;
}

#[derive(Debug, Clone)]
pub struct SfxFooter {
    pub bundle_offset: u64,
    pub bundle_len: u64,
    pub version: String,
    pub bundle_hash8: [u8; 8],
}

impl SfxFooter {
    pub fn hash8_hex(&self) -> String {
        hex::encode(self.bundle_hash8)
    }
}

#[derive(Debug, Clone)]
pub struct PackStats {
    pub files_count: usize,
    pub total_raw_bytes: u64,
    pub bundle_bytes: u64,
    pub final_exe_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ExtractProgress {
    pub current_file: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

pub fn compress_lzms(raw: &[u8]) -> Result<Vec<u8>, String> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let mut handle: isize = 0;
        if CreateCompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) == 0 {
            return Err("Nie udało się utworzyć kompresora Windows LZMS".into());
        }
        let mut needed: usize = 0;
        let _ = Compress(
            handle,
            raw.as_ptr(),
            raw.len(),
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed == 0 {
            needed = raw.len() + 4096;
        }
        let mut out = vec![0u8; needed];
        let mut actual: usize = 0;
        let ok = Compress(
            handle,
            raw.as_ptr(),
            raw.len(),
            out.as_mut_ptr(),
            out.len(),
            &mut actual,
        );
        CloseCompressor(handle);
        if ok == 0 {
            return Err("Błąd kompresji danych (LZMS)".into());
        }
        out.truncate(actual);
        Ok(out)
    }
}

pub fn decompress_lzms(compressed: &[u8], expected_raw_len: usize) -> Result<Vec<u8>, String> {
    if expected_raw_len == 0 {
        return Ok(Vec::new());
    }
    unsafe {
        let mut handle: isize = 0;
        if CreateDecompressor(COMPRESS_ALGORITHM_LZMS, std::ptr::null(), &mut handle) == 0 {
            return Err("Nie udało się utworzyć dekompresora Windows LZMS".into());
        }
        let mut out = vec![0u8; expected_raw_len];
        let mut actual: usize = 0;
        let ok = Decompress(
            handle,
            compressed.as_ptr(),
            compressed.len(),
            out.as_mut_ptr(),
            out.len(),
            &mut actual,
        );
        CloseDecompressor(handle);
        if ok == 0 || actual != expected_raw_len {
            return Err("Błąd dekompresji archiwum (LZMS)".into());
        }
        Ok(out)
    }
}

pub fn pack_directory_into_sfx(
    source_dir: &Path,
    stub_exe: &Path,
    output_exe: &Path,
    version: &str,
) -> Result<PackStats, String> {
    if !source_dir.is_dir() {
        return Err(format!("Brak katalogu źródłowego: {}", source_dir.display()));
    }
    let stub_bytes = fs::read(stub_exe)
        .map_err(|e| format!("Nie można odczytać pliku bazowego {}: {e}", stub_exe.display()))?;

    let mut files = Vec::new();
    collect_files_recursive(source_dir, source_dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut archive = Vec::with_capacity(1024 * 1024);
    archive.extend_from_slice(ARCHIVE_MAGIC);
    archive.extend_from_slice(&(files.len() as u32).to_le_bytes());

    let mut total_raw_bytes: u64 = 0;
    for (rel_path, abs_path) in &files {
        let raw = fs::read(abs_path)
            .map_err(|e| format!("Błąd odczytu pliku {}: {e}", abs_path.display()))?;
        let raw_len = raw.len() as u64;
        total_raw_bytes += raw_len;

        let digest: [u8; 32] = Sha256::digest(&raw).into();
        let comp = compress_lzms(&raw)?;

        let path_bytes = rel_path.as_bytes();
        let path_len = u16::try_from(path_bytes.len())
            .map_err(|_| format!("Zbyt długa ścieżka: {rel_path}"))?;

        archive.extend_from_slice(&path_len.to_le_bytes());
        archive.extend_from_slice(path_bytes);
        archive.extend_from_slice(&raw_len.to_le_bytes());
        archive.extend_from_slice(&(comp.len() as u64).to_le_bytes());
        archive.extend_from_slice(&digest);
        archive.extend_from_slice(&comp);
    }

    let bundle_offset = stub_bytes.len() as u64;
    let bundle_len = archive.len() as u64;
    let bundle_digest: [u8; 32] = Sha256::digest(&archive).into();
    let mut hash8 = [0u8; 8];
    hash8.copy_from_slice(&bundle_digest[..8]);

    let mut ver_buf = [0u8; 16];
    let ver_bytes = version.as_bytes();
    let copy_len = ver_bytes.len().min(16);
    ver_buf[..copy_len].copy_from_slice(&ver_bytes[..copy_len]);

    if let Some(parent) = output_exe.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut out_file = File::create(output_exe)
        .map_err(|e| format!("Nie można utworzyć pliku {}: {e}", output_exe.display()))?;
    out_file
        .write_all(&stub_bytes)
        .and_then(|_| out_file.write_all(&archive))
        .and_then(|_| out_file.write_all(&bundle_offset.to_le_bytes()))
        .and_then(|_| out_file.write_all(&bundle_len.to_le_bytes()))
        .and_then(|_| out_file.write_all(&ver_buf))
        .and_then(|_| out_file.write_all(&hash8))
        .and_then(|_| out_file.write_all(FOOTER_MAGIC))
        .map_err(|e| format!("Błąd zapisu SFX {}: {e}", output_exe.display()))?;

    let final_exe_bytes = bundle_offset + bundle_len + FOOTER_SIZE as u64;
    Ok(PackStats {
        files_count: files.len(),
        total_raw_bytes,
        bundle_bytes: bundle_len,
        final_exe_bytes,
    })
}

pub fn read_sfx_footer(exe_path: &Path) -> Result<SfxFooter, String> {
    let mut f =
        File::open(exe_path).map_err(|e| format!("Nie można otworzyć pliku wykonywalnego: {e}"))?;
    let total_len = f
        .metadata()
        .map_err(|e| format!("Błąd metadanych pliku: {e}"))?
        .len();
    if total_len < FOOTER_SIZE as u64 {
        return Err("Plik nie zawiera wbudowanego archiwum aplikacji".into());
    }
    f.seek(SeekFrom::End(-(FOOTER_SIZE as i64)))
        .map_err(|e| format!("Błąd odczytu stopki SFX: {e}"))?;
    let mut buf = [0u8; FOOTER_SIZE];
    f.read_exact(&mut buf)
        .map_err(|e| format!("Niepełna stopka SFX: {e}"))?;

    if &buf[40..48] != FOOTER_MAGIC {
        return Err("Brak sygnatury TTBUNDL1 w pliku instalatora".into());
    }

    let bundle_offset = u64::from_le_bytes(buf[0..8].try_into().unwrap());
    let bundle_len = u64::from_le_bytes(buf[8..16].try_into().unwrap());
    if bundle_offset + bundle_len + FOOTER_SIZE as u64 != total_len {
        return Err("Uszkodzony rozmiar paczki instalacyjnej".into());
    }
    let ver_end = buf[16..32].iter().position(|&b| b == 0).unwrap_or(16);
    let version = String::from_utf8_lossy(&buf[16..16 + ver_end]).into_owned();
    let mut bundle_hash8 = [0u8; 8];
    bundle_hash8.copy_from_slice(&buf[32..40]);

    Ok(SfxFooter {
        bundle_offset,
        bundle_len,
        version,
        bundle_hash8,
    })
}

pub fn extract_stub_binary(
    exe_path: &Path,
    footer: &SfxFooter,
    dest_exe: &Path,
) -> Result<(), String> {
    let mut src = File::open(exe_path).map_err(|e| e.to_string())?;
    let mut stub = vec![0u8; footer.bundle_offset as usize];
    src.read_exact(&mut stub).map_err(|e| e.to_string())?;
    if let Some(parent) = dest_exe.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(dest_exe, &stub).map_err(|e| format!("Błąd zapisu deinstalatora: {e}"))
}

pub fn extract_sfx_to_dir<F>(
    exe_path: &Path,
    footer: &SfxFooter,
    target_dir: &Path,
    mut on_progress: F,
) -> Result<usize, String>
where
    F: FnMut(ExtractProgress),
{
    let mut f = File::open(exe_path).map_err(|e| format!("Nie można otworzyć instalatora: {e}"))?;
    f.seek(SeekFrom::Start(footer.bundle_offset))
        .map_err(|e| e.to_string())?;

    let mut hdr = [0u8; 12];
    f.read_exact(&mut hdr).map_err(|e| e.to_string())?;
    if &hdr[0..8] != ARCHIVE_MAGIC {
        return Err("Nieprawidłowy nagłówek archiwum TurboTorrent".into());
    }
    let files_total = u32::from_le_bytes(hdr[8..12].try_into().unwrap()) as usize;

    // Pass 1 over metadata headers or decode in memory? Archive fits easily in ~20 MB RAM,
    // enabling instant bundle hash check + accurate byte total for smooth progress bar.
    f.seek(SeekFrom::Start(footer.bundle_offset))
        .map_err(|e| e.to_string())?;
    let mut archive = vec![0u8; footer.bundle_len as usize];
    f.read_exact(&mut archive)
        .map_err(|e| format!("Błąd odczytu paczki z pliku EXE: {e}"))?;

    let digest: [u8; 32] = Sha256::digest(&archive).into();
    if digest[..8] != footer.bundle_hash8 {
        return Err("Plik instalatora jest uszkodzony (błąd sumy kontrolnej paczki)".into());
    }

    let mut scan_pos = 12usize;
    let mut bytes_total = 0u64;
    for _ in 0..files_total {
        if scan_pos + 2 > archive.len() {
            return Err("Uszkodzona struktura archiwum".into());
        }
        let path_len = u16::from_le_bytes(archive[scan_pos..scan_pos + 2].try_into().unwrap()) as usize;
        scan_pos += 2 + path_len;
        if scan_pos + 48 > archive.len() {
            return Err("Uszkodzony wpis pliku w archiwum".into());
        }
        let raw_size = u64::from_le_bytes(archive[scan_pos..scan_pos + 8].try_into().unwrap());
        let comp_size = u64::from_le_bytes(archive[scan_pos + 8..scan_pos + 16].try_into().unwrap());
        bytes_total += raw_size;
        scan_pos += 16 + 32 + comp_size as usize;
    }

    fs::create_dir_all(target_dir)
        .map_err(|e| format!("Nie można utworzyć folderu docelowego: {e}"))?;

    let mut pos = 12usize;
    let mut bytes_done = 0u64;
    for idx in 0..files_total {
        let path_len = u16::from_le_bytes(archive[pos..pos + 2].try_into().unwrap()) as usize;
        pos += 2;
        let rel_str = std::str::from_utf8(&archive[pos..pos + path_len])
            .map_err(|_| "Nieprawidłowe kodowanie nazwy pliku w archiwum")?;
        pos += path_len;

        let raw_size = u64::from_le_bytes(archive[pos..pos + 8].try_into().unwrap());
        let comp_size = u64::from_le_bytes(archive[pos + 8..pos + 16].try_into().unwrap()) as usize;
        pos += 16;

        let expected_sha: [u8; 32] = archive[pos..pos + 32].try_into().unwrap();
        pos += 32;

        let comp_slice = &archive[pos..pos + comp_size];
        pos += comp_size;

        on_progress(ExtractProgress {
            current_file: rel_str.to_string(),
            files_done: idx,
            files_total,
            bytes_done,
            bytes_total,
        });

        let dest_path = sanitize_join(target_dir, rel_str)?;
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Nie można utworzyć podkatalogu: {e}"))?;
        }

        let raw = decompress_lzms(comp_slice, raw_size as usize)?;
        let actual_sha: [u8; 32] = Sha256::digest(&raw).into();
        if actual_sha != expected_sha {
            return Err(format!("Błąd weryfikacji SHA-256 pliku: {rel_str}"));
        }

        fs::write(&dest_path, &raw)
            .map_err(|e| format!("Błąd zapisu pliku {}: {e}", dest_path.display()))?;
        bytes_done += raw_size;
    }

    on_progress(ExtractProgress {
        current_file: "Gotowe".to_string(),
        files_done: files_total,
        files_total,
        bytes_done: bytes_total,
        bytes_total,
    });

    Ok(files_total)
}

fn sanitize_join(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let mut clean = PathBuf::from(root);
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            _ => return Err(format!("Niebezpieczna ścieżka w archiwum: {rel}")),
        }
    }
    Ok(clean)
}

fn collect_files_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Błąd odczytu katalogu {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_files_recursive(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, p));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_lzms_roundtrip() {
        let data: Vec<u8> = (0..100_000).map(|i| ((i * 31) % 251) as u8).collect();
        let comp = compress_lzms(&data).unwrap();
        assert!(comp.len() < data.len());
        let dec = decompress_lzms(&comp, data.len()).unwrap();
        assert_eq!(dec, data);
    }

    #[test]
    fn test_pack_and_extract_sfx_with_nested_dirs_and_sha256() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tt_sfx_{uniq}"));
        let src = base.join("src");
        let dst = base.join("dst");
        fs::create_dir_all(src.join("data/flutter_assets")).unwrap();

        let f1 = vec![0x5Au8; 65_536];
        let f2 = b"TurboTorrent v1.0.0 asset test".to_vec();
        fs::write(src.join("turbotorrent.exe"), &f1).unwrap();
        fs::write(src.join("data/flutter_assets/manifest.json"), &f2).unwrap();

        let stub = base.join("stub.exe");
        fs::write(&stub, b"MZ_FAKE_STUB_HEADER_BYTES").unwrap();
        let out_sfx = base.join("out_sfx.exe");

        let stats = pack_directory_into_sfx(&src, &stub, &out_sfx, "1.0.0").unwrap();
        assert_eq!(stats.files_count, 2);

        let footer = read_sfx_footer(&out_sfx).unwrap();
        assert_eq!(footer.version, "1.0.0");

        let mut progress_calls = 0usize;
        let extracted = extract_sfx_to_dir(&out_sfx, &footer, &dst, |_| {
            progress_calls += 1;
        })
        .unwrap();
        assert_eq!(extracted, 2);
        assert!(progress_calls >= 2);
        assert_eq!(fs::read(dst.join("turbotorrent.exe")).unwrap(), f1);
        assert_eq!(
            fs::read(dst.join("data/flutter_assets/manifest.json")).unwrap(),
            f2
        );

        // Corrupt a byte inside the compressed payload -> must reject by checksum
        let mut corrupted = fs::read(&out_sfx).unwrap();
        corrupted[30] ^= 0xFF;
        fs::write(&out_sfx, &corrupted).unwrap();
        let err = extract_sfx_to_dir(&out_sfx, &footer, &dst, |_| {});
        assert!(err.is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
