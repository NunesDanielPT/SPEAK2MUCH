//! Automatic backups: the data folder zipped into `backups/` (or `S2M_BACKUP_DIR`),
//! keeping the newest few. Restoring = stop the server, unzip into the data folder.

use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct BackupCfg {
    /// hours between backups (0 = only when an admin asks)
    pub every_hours: u64,
    pub keep: usize,
    pub dir: PathBuf,
    /// also zip the file rooms' files (can be big)
    pub files: bool,
}

impl BackupCfg {
    pub fn from_env(data_dir: &Path) -> Self {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or_else(|_| d.to_string());
        Self {
            every_hours: env("S2M_BACKUP_HOURS", "24").parse().unwrap_or(24),
            keep: env("S2M_BACKUP_KEEP", "7")
                .parse::<usize>()
                .unwrap_or(7)
                .max(1),
            dir: std::env::var("S2M_BACKUP_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|_| data_dir.join("backups")),
            files: !matches!(
                env("S2M_BACKUP_FILES", "true").to_lowercase().as_str(),
                "false" | "0" | "no" | "off"
            ),
        }
    }
}

/// Zips the data folder now. Returns the file name and its size.
pub fn make(data_dir: &Path, cfg: &BackupCfg) -> std::io::Result<(String, u64)> {
    std::fs::create_dir_all(&cfg.dir)?;
    let stamp = chrono_stamp();
    let name = format!("s2m-backup-{stamp}.zip");
    let tmp = cfg.dir.join(format!("{name}.part"));
    let out = std::fs::File::create(&tmp)?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(out));
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .large_file(true);
    let backup_dir = cfg.dir.canonicalize().unwrap_or(cfg.dir.clone());
    let mut stack = vec![data_dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() {
                let canon = p.canonicalize().unwrap_or(p.clone());
                if canon == backup_dir {
                    continue;
                }
                if !cfg.files
                    && p.file_name().map(|n| n == "files").unwrap_or(false)
                    && d == data_dir
                {
                    continue;
                }
                stack.push(p);
            } else if md.is_file() {
                let fname = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if fname.ends_with(".tmp")
                    || fname.ends_with(".mirror-part")
                    || fname.ends_with(".part")
                {
                    continue;
                }
                let Ok(rel) = p.strip_prefix(data_dir) else {
                    continue;
                };
                let rel = rel.to_string_lossy().replace('\\', "/");
                zip.start_file(rel, opts).map_err(std::io::Error::other)?;
                let mut f = std::fs::File::open(&p)?;
                std::io::copy(&mut f, &mut zip)?;
            }
        }
    }
    let mut w = zip.finish().map_err(std::io::Error::other)?;
    w.flush()?;
    drop(w);
    let path = cfg.dir.join(&name);
    std::fs::rename(&tmp, &path)?;
    let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    prune(cfg);
    Ok((name, bytes))
}

/// Keeps only the newest `keep` backups.
fn prune(cfg: &BackupCfg) {
    let Ok(rd) = std::fs::read_dir(&cfg.dir) else {
        return;
    };
    let mut zips: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .map(|n| {
                    let n = n.to_string_lossy();
                    n.starts_with("s2m-backup-") && n.ends_with(".zip")
                })
                .unwrap_or(false)
        })
        .collect();
    zips.sort();
    while zips.len() > cfg.keep {
        let old = zips.remove(0);
        let _ = std::fs::remove_file(&old);
    }
}

/// YYYYMMDD-HHMMSS in UTC, without a date crate.
fn chrono_stamp() -> String {
    let t = crate::store::now();
    let (days, secs) = (t / 86_400, t % 86_400);
    // civil from days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zips_and_keeps_newest() {
        let root = std::env::temp_dir().join("s2m-backup-test");
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("data");
        std::fs::create_dir_all(data.join("files/3")).unwrap();
        std::fs::write(data.join("perms.json"), b"{}").unwrap();
        std::fs::write(data.join("files/3/a.bin"), vec![7u8; 1000]).unwrap();
        let cfg = BackupCfg {
            every_hours: 24,
            keep: 2,
            dir: data.join("backups"),
            files: true,
        };
        for i in 0..3 {
            // different names: fake older ones
            std::fs::create_dir_all(&cfg.dir).unwrap();
            std::fs::write(
                cfg.dir.join(format!("s2m-backup-2000010{i}-000000.zip")),
                b"x",
            )
            .unwrap();
        }
        let (name, bytes) = make(&data, &cfg).unwrap();
        assert!(bytes > 0);
        let left: Vec<_> = std::fs::read_dir(&cfg.dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 2);
        let f = std::fs::File::open(cfg.dir.join(&name)).unwrap();
        let mut z = zip::ZipArchive::new(f).unwrap();
        let names: Vec<String> = (0..z.len())
            .map(|i| z.by_index(i).unwrap().name().to_string())
            .collect();
        assert!(names.contains(&"perms.json".to_string()));
        assert!(names.contains(&"files/3/a.bin".to_string()));
        assert!(!names.iter().any(|n| n.starts_with("backups")));
        assert_eq!(chrono_stamp().len(), 15);
    }
}
