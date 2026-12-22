use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const VIRTUAL_SKIP_PREFIXES: &[&str] = &["/proc", "/sys", "/dev", "/run", "/snap"];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub name_lower: String,
    pub parent: String,
    pub is_dir: bool,
    pub size: u64,
    pub ext_lower: String,
}

impl FileEntry {
    pub fn full_path(&self) -> PathBuf {
        Path::new(&self.parent).join(&self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindFilter {
    All,
    FilesOnly,
    DirsOnly,
}

#[derive(Debug, Clone)]
pub struct SearchOptions {
    pub kind: KindFilter,
    pub case_sensitive: bool,
    pub match_full_path: bool,
    pub max_results: usize,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            kind: KindFilter::All,
            case_sensitive: false,
            match_full_path: false,
            max_results: 5000,
        }
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut val = bytes as f64;
    for &unit in UNITS {
        if val < 1000.0 || unit == "TB" {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{val:.1} {unit}")
            };
        }
        val /= 1000.0;
    }
    format!("{val:.1} TB")
}

pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn build_index(
    root: &Path,
    cancel: Option<&AtomicBool>,
    progress_counter: Option<&AtomicUsize>,
) -> Vec<FileEntry> {
    let mut entries = Vec::with_capacity(8192);
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        if let Some(flag) = cancel {
            if flag.load(Ordering::Relaxed) {
                break;
            }
        }

        let dir_str = dir.to_string_lossy().to_string();
        if VIRTUAL_SKIP_PREFIXES
            .iter()
            .any(|pre| dir_str == *pre || dir_str.starts_with(&format!("{pre}/")))
        {
            continue;
        }

        let read_dir = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(_) => continue,
        };

        for item in read_dir.flatten() {
            let file_type = match item.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            // Do not follow symlinks to avoid cycles
            if file_type.is_symlink() {
                continue;
            }

            let is_dir = file_type.is_dir();
            let name = item.file_name().to_string_lossy().to_string();
            let name_lower = name.to_ascii_lowercase();
            let ext_lower = if is_dir {
                String::new()
            } else {
                Path::new(&name)
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default()
            };
            let size = if is_dir {
                0
            } else {
                item.metadata().map(|m| m.len()).unwrap_or(0)
            };

            if is_dir {
                stack.push(item.path());
            }

            entries.push(FileEntry {
                name,
                name_lower,
                parent: dir_str.clone(),
                is_dir,
                size,
                ext_lower,
            });

            if let Some(counter) = progress_counter {
                counter.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    entries
}

pub fn search_index(
    entries: &[FileEntry],
    query: &str,
    opts: &SearchOptions,
) -> Vec<usize> {
    let mut kind = opts.kind;
    let mut required_ext: Option<String> = None;
    let mut terms: Vec<String> = Vec::new();

    for raw_token in query.split_whitespace() {
        let lower = raw_token.to_ascii_lowercase();
        if lower == "dir:" || lower == "folder:" {
            kind = KindFilter::DirsOnly;
        } else if lower == "file:" {
            kind = KindFilter::FilesOnly;
        } else if let Some(ext) = lower.strip_prefix("ext:") {
            let clean = ext.trim_start_matches('.').to_string();
            if !clean.is_empty() {
                required_ext = Some(clean);
            }
        } else if opts.case_sensitive {
            terms.push(raw_token.to_string());
        } else {
            terms.push(lower);
        }
    }

    let mut prefix_hits = Vec::new();
    let mut other_hits = Vec::new();

    for (idx, entry) in entries.iter().enumerate() {
        match kind {
            KindFilter::FilesOnly if entry.is_dir => continue,
            KindFilter::DirsOnly if !entry.is_dir => continue,
            _ => {}
        }

        if let Some(req_ext) = &required_ext {
            if entry.is_dir || entry.ext_lower != *req_ext {
                continue;
            }
        }

        if terms.is_empty() {
            other_hits.push(idx);
            if other_hits.len() >= opts.max_results {
                break;
            }
            continue;
        }

        let target_owned: String;
        let target: &str = if opts.match_full_path {
            target_owned = if opts.case_sensitive {
                format!("{}/{}", entry.parent, entry.name)
            } else {
                format!("{}/{}", entry.parent.to_ascii_lowercase(), entry.name_lower)
            };
            &target_owned
        } else if opts.case_sensitive {
            &entry.name
        } else {
            &entry.name_lower
        };

        let matched = terms.iter().all(|term| {
            if term.contains('*') || term.contains('?') {
                wildcard_match(term, target)
            } else {
                target.contains(term.as_str())
            }
        });

        if matched {
            let is_prefix = terms
                .first()
                .is_some_and(|t| !t.contains('*') && !t.contains('?') && entry.name_lower.starts_with(&t.to_ascii_lowercase()));
            if is_prefix {
                prefix_hits.push(idx);
            } else {
                other_hits.push(idx);
            }
            if prefix_hits.len() + other_hits.len() >= opts.max_results {
                break;
            }
        }
    }

    prefix_hits.extend(other_hits);
    prefix_hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<FileEntry> {
        vec![
            FileEntry {
                name: "main.rs".into(),
                name_lower: "main.rs".into(),
                parent: "/home/manu/project/src".into(),
                is_dir: false,
                size: 1024,
                ext_lower: "rs".into(),
            },
            FileEntry {
                name: "Cargo.toml".into(),
                name_lower: "cargo.toml".into(),
                parent: "/home/manu/project".into(),
                is_dir: false,
                size: 512,
                ext_lower: "toml".into(),
            },
            FileEntry {
                name: "downloads".into(),
                name_lower: "downloads".into(),
                parent: "/home/manu".into(),
                is_dir: true,
                size: 0,
                ext_lower: String::new(),
            },
            FileEntry {
                name: "cachyos-desktop.iso".into(),
                name_lower: "cachyos-desktop.iso".into(),
                parent: "/home/manu/downloads".into(),
                is_dir: false,
                size: 2_500_000_000,
                ext_lower: "iso".into(),
            },
        ]
    }

    #[test]
    fn wildcard_matching_works() {
        assert!(wildcard_match("*.rs", "main.rs"));
        assert!(wildcard_match("cachy*desktop.???", "cachyos-desktop.iso"));
        assert!(!wildcard_match("*.png", "main.rs"));
    }

    #[test]
    fn ext_and_kind_filters_work() {
        let entries = sample_entries();
        let opts = SearchOptions::default();

        let iso_hits = search_index(&entries, "ext:iso", &opts);
        assert_eq!(iso_hits, vec![3]);

        let dir_hits = search_index(&entries, "dir:", &opts);
        assert_eq!(dir_hits, vec![2]);

        let multi = search_index(&entries, "cachy iso", &opts);
        assert_eq!(multi, vec![3]);
    }

    #[test]
    fn case_sensitive_and_path_search_work() {
        let entries = sample_entries();
        let cs_opts = SearchOptions {
            case_sensitive: true,
            ..Default::default()
        };
        assert_eq!(search_index(&entries, "Cargo", &cs_opts), vec![1]);
        assert!(search_index(&entries, "cargo", &cs_opts).is_empty());

        let path_opts = SearchOptions {
            match_full_path: true,
            ..Default::default()
        };
        assert_eq!(search_index(&entries, "project/src main", &path_opts), vec![0]);
    }

    #[test]
    fn build_index_scans_temp_directory() {
        let tmp = std::env::temp_dir().join("everytux_unit_test_dir");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("sub")).unwrap();
        fs::write(tmp.join("alpha.txt"), b"abc").unwrap();
        fs::write(tmp.join("sub/beta.rs"), b"fn main() {}").unwrap();

        let indexed = build_index(&tmp, None, None);
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(indexed.len(), 3); // sub, alpha.txt, beta.rs
        let rs_hits = search_index(&indexed, "ext:rs", &SearchOptions::default());
        assert_eq!(rs_hits.len(), 1);
        assert_eq!(indexed[rs_hits[0]].name, "beta.rs");
    }
}
