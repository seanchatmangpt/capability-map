use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub fn run(root: &Path, out: &Path, interval_secs: u64, use_groq: bool) -> anyhow::Result<()> {
    println!(
        "[watch] Watching {} (interval: {}s)",
        root.display(),
        interval_secs
    );
    println!("[watch] Press Ctrl+C to stop.");

    // Initial scan
    let rec = crate::scanner::scan_with_opts(&[root.to_path_buf()], out, use_groq, false, None)?;
    println!(
        "[watch] Initial scan complete: {} files, receipt={}",
        rec.file_count,
        &rec.id[..8]
    );

    // Build initial mtime snapshot
    let mut mtimes: HashMap<PathBuf, SystemTime> = snapshot_mtimes(root);

    loop {
        std::thread::sleep(Duration::from_secs(interval_secs));

        let current = snapshot_mtimes(root);

        let changed: Vec<PathBuf> = current
            .iter()
            .filter(|(path, &mtime)| {
                mtimes.get(*path).map(|&old| old != mtime).unwrap_or(false)
            })
            .map(|(p, _)| p.clone())
            .collect();

        let added: Vec<PathBuf> = current
            .keys()
            .filter(|p| !mtimes.contains_key(*p))
            .cloned()
            .collect();

        if !changed.is_empty() || !added.is_empty() {
            let ts = chrono::Utc::now().format("%H:%M:%S");
            let n = changed.len() + added.len();
            // Print one line per changed/added file (up to 5, then summarise)
            let all_changed: Vec<&PathBuf> = changed.iter().chain(added.iter()).collect();
            let show = all_changed.len().min(5);
            for p in &all_changed[..show] {
                println!(
                    "[watch] {} change detected: {} (modified)",
                    ts,
                    p.display()
                );
            }
            if all_changed.len() > 5 {
                println!(
                    "[watch] {} ... and {} more file(s)",
                    ts,
                    all_changed.len() - 5
                );
            }
            println!("[watch] {} {} file(s) changed/added — rescanning...", ts, n);
            let rec = crate::scanner::scan_with_opts(&[root.to_path_buf()], out, use_groq, true, None)?;
            println!(
                "[watch] Rescan complete: {} files total, receipt={}",
                rec.file_count,
                &rec.id[..8]
            );
        }

        mtimes = current;
    }
}

fn snapshot_mtimes(root: &Path) -> HashMap<PathBuf, SystemTime> {
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .build();
    walker
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|ft| ft.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let mtime = e.metadata().ok()?.modified().ok()?;
            Some((e.path().to_path_buf(), mtime))
        })
        .collect()
}
