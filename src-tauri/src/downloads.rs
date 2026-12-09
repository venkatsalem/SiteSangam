//! Where downloads are saved and how finished ones are shown to the user.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Remembers downloads that are running or done, reserves in-flight target paths so concurrent
/// downloads do not collide, and records finished paths so only app-downloaded files may be opened.
#[derive(Default)]
pub struct DownloadTracker {
    next_id: AtomicU64,
    inner: Mutex<TrackerInner>,
}

#[derive(Default)]
struct TrackerInner {
    pending_by_id: HashMap<String, PathBuf>,
    #[cfg_attr(windows, allow(dead_code))]
    pending_by_url: HashMap<String, VecDeque<(String, PathBuf)>>,
    reserved: HashSet<PathBuf>,
    finished: HashSet<PathBuf>,
}

impl DownloadTracker {
    /// Reserves a unique destination path and allocates a unique monotonic download ID.
    pub fn reserve_destination(
        &self,
        configured_dir: &str,
        proposed: &Path,
        preferred_name: Option<&str>,
    ) -> (String, PathBuf) {
        let os_dir = dirs::download_dir();
        self.reserve_destination_with_os_dir(
            configured_dir,
            proposed,
            preferred_name,
            os_dir.as_deref(),
        )
    }

    fn reserve_destination_with_os_dir(
        &self,
        configured_dir: &str,
        proposed: &Path,
        preferred_name: Option<&str>,
        os_download_dir: Option<&Path>,
    ) -> (String, PathBuf) {
        let id = format!("dl-{}", self.next_id.fetch_add(1, Ordering::Relaxed) + 1);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let target = normalize_path(&resolve_destination_with_reserved(
            configured_dir,
            proposed,
            preferred_name,
            os_download_dir,
            &inner.reserved,
        ));
        inner.reserved.insert(target.clone());
        inner.pending_by_id.insert(id.clone(), target.clone());
        (id, target)
    }

    /// Associates a URL with an already-reserved download ID (FIFO) for platforms whose
    /// completion callback reports only the URL.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn record_url_mapping(&self, url: &str, id: &str, path: &Path) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner
            .pending_by_url
            .entry(url.to_owned())
            .or_default()
            .push_back((id.to_owned(), normalize_path(path)));
    }

    /// Marks a download finished by ID, releasing its reservation and returning the final path.
    pub fn ended(&self, id: &str, reported: Option<PathBuf>, success: bool) -> Option<PathBuf> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let planned = inner.pending_by_id.remove(id);
        if let Some(ref p) = planned {
            inner.reserved.remove(p);
        }
        let reported_norm = reported.map(|p| normalize_path(&p));
        if let Some(ref r) = reported_norm {
            inner.reserved.remove(r);
        }
        let path = reported_norm.or(planned);
        if success {
            if let Some(ref p) = path {
                inner.finished.insert(p.clone());
            }
        }
        path
    }

    /// Pairs a URL-keyed completion event with the oldest pending download for that URL.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn ended_by_url(
        &self,
        url: &str,
        reported: Option<PathBuf>,
        success: bool,
    ) -> (String, Option<PathBuf>) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (popped, empty) = match inner.pending_by_url.get_mut(url) {
            Some(q) => (q.pop_front(), q.is_empty()),
            None => (None, false),
        };
        if empty {
            inner.pending_by_url.remove(url);
        }
        let reported_norm = reported.map(|p| normalize_path(&p));
        if let Some(ref r) = reported_norm {
            inner.reserved.remove(r);
        }
        match popped {
            Some((id, planned)) => {
                inner.pending_by_id.remove(&id);
                inner.reserved.remove(&planned);
                let path = reported_norm.or(Some(planned));
                if success {
                    if let Some(ref p) = path {
                        inner.finished.insert(p.clone());
                    }
                }
                (id, path)
            }
            None => {
                if success {
                    if let Some(ref p) = reported_norm {
                        inner.finished.insert(p.clone());
                    }
                }
                (url.to_owned(), reported_norm)
            }
        }
    }

    pub fn is_known(&self, path: &Path) -> bool {
        let norm = normalize_path(path);
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.finished.contains(&norm)
    }
}

/// Normalizes platform path separators and strips extended-length Windows prefixes (`\\?\`).
pub fn normalize_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        let s = path.to_string_lossy();
        let stripped = if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{}", rest)
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            rest.to_owned()
        } else {
            s.into_owned()
        };
        PathBuf::from(stripped.replace('/', r"\"))
    }
    #[cfg(not(windows))]
    {
        path.to_owned()
    }
}

/// Parses `filename*` (RFC 5987) or `filename` from a `Content-Disposition` HTTP header.
pub fn parse_content_disposition_filename(header: &str) -> Option<String> {
    let mut filename_ext: Option<String> = None;
    let mut filename_plain: Option<String> = None;

    for part in split_header_params(header).into_iter().skip(1) {
        let Some((raw_key, raw_val)) = part.split_once('=') else {
            continue;
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let val = raw_val.trim();
        if key == "filename*" {
            if let Some(decoded) = parse_rfc5987_value(val).and_then(|s| sanitize_file_name(&s)) {
                filename_ext = Some(decoded);
            }
        } else if key == "filename" {
            let unquoted = unquote_header_value(val);
            if let Some(clean) = sanitize_file_name(&unquoted) {
                filename_plain = Some(clean);
            }
        }
    }

    filename_ext.or(filename_plain)
}

fn split_header_params(header: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, ch) in header.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_quotes = !in_quotes;
            continue;
        }
        if !in_quotes && ch == ';' {
            parts.push(&header[start..idx]);
            start = idx + 1;
        }
    }
    parts.push(&header[start..]);
    parts
}

fn unquote_header_value(val: &str) -> String {
    let inner = val
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(val);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_rfc5987_value(val: &str) -> Option<String> {
    let unquoted = unquote_header_value(val);
    let (_, rest) = unquoted.split_once('\'')?;
    let (_, encoded) = rest.split_once('\'')?;
    Some(percent_decode_utf8(encoded))
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Keeps only the final path segment and strips Windows-illegal / control characters.
pub fn sanitize_file_name(raw: &str) -> Option<String> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let mut cleaned = String::with_capacity(base.len());
    for c in base.chars() {
        if c.is_control() {
            continue;
        }
        if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
            cleaned.push('_');
        } else {
            cleaned.push(c);
        }
    }
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Chooses the file to write. A configured folder wins for default downloads when it can be
/// created; explicit "Save As..." folders and fallback paths are kept. Existing files are never
/// overwritten.
#[cfg(test)]
pub fn resolve_destination(configured_dir: &str, proposed: &Path) -> PathBuf {
    let os_dir = dirs::download_dir();
    resolve_destination_with_reserved(
        configured_dir,
        proposed,
        None,
        os_dir.as_deref(),
        &HashSet::new(),
    )
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let a = normalize_path(a);
    let b = normalize_path(b);
    #[cfg(windows)]
    {
        let ac: Vec<String> = a
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        let bc: Vec<String> = b
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect();
        ac == bc
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn resolve_destination_with_reserved(
    configured_dir: &str,
    proposed: &Path,
    preferred_name: Option<&str>,
    os_download_dir: Option<&Path>,
    reserved: &HashSet<PathBuf>,
) -> PathBuf {
    let configured = configured_dir.trim();
    let preferred = preferred_name.and_then(sanitize_file_name);
    let proposed_name = proposed
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .and_then(|n| sanitize_file_name(&n));
    let file_name = preferred
        .or(proposed_name)
        .unwrap_or_else(|| "download".to_owned());

    let dir = if !configured.is_empty() {
        let dir = normalize_path(&PathBuf::from(configured));
        if dir.is_absolute() && std::fs::create_dir_all(&dir).is_ok() {
            let parent_empty = proposed
                .parent()
                .map(|p| p.as_os_str().is_empty())
                .unwrap_or(true);
            let matches_configured = proposed
                .parent()
                .map(|p| same_dir(p, &dir))
                .unwrap_or(false);
            let matches_os_downloads = os_download_dir
                .and_then(|os_dir| proposed.parent().map(|p| same_dir(p, os_dir)))
                .unwrap_or(false);
            if parent_empty || matches_configured || matches_os_downloads {
                Some(dir)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    match dir {
        Some(dir) => unique_path_avoiding(&dir, &file_name, reserved),
        None => {
            let candidate = normalize_path(proposed);
            if reserved.contains(&candidate) {
                if let Some(parent) = candidate.parent() {
                    let cand_name = candidate
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                        .unwrap_or(file_name);
                    return unique_path_avoiding(parent, &cand_name, reserved);
                }
            }
            candidate
        }
    }
}

fn unique_path_avoiding(dir: &Path, file_name: &str, reserved: &HashSet<PathBuf>) -> PathBuf {
    let candidate = normalize_path(&dir.join(file_name));
    if !candidate.exists() && !reserved.contains(&candidate) {
        return candidate;
    }
    // Split at the first dot after the first character so "a.tar.gz" becomes "a (1).tar.gz".
    let split = file_name
        .char_indices()
        .skip(1)
        .find(|(_, c)| *c == '.')
        .map(|(i, _)| i);
    let (stem, ext) = match split {
        Some(i) => file_name.split_at(i),
        None => (file_name, ""),
    };
    (1u32..)
        .map(|n| normalize_path(&dir.join(format!("{stem} ({n}){ext}"))))
        .find(|p| !p.exists() && !reserved.contains(p))
        .unwrap_or(candidate)
}

pub fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Shows the file in the system file manager.
pub fn reveal(path: &Path) -> Result<(), String> {
    let path = normalize_path(path);
    if !path.exists() {
        return Err("The downloaded file was moved or deleted.".to_owned());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open the folder: {}", e))
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open the folder: {}", e))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let dir = path.parent().unwrap_or(&path);
        std::process::Command::new("xdg-open")
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Failed to open the folder: {}", e))
    }
}

/// Opens the file with its default application.
pub fn open(path: &Path) -> Result<(), String> {
    let path = normalize_path(path);
    if !path.exists() {
        return Err("The downloaded file was moved or deleted.".to_owned());
    }
    #[cfg(windows)]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");

    command
        .arg(&path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open the file: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sitesangam-dl-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn uses_configured_folder_and_keeps_name() {
        let dir = temp_dir("cfg");
        let target = dir.join("nested");
        let os_dl = dirs::download_dir().unwrap_or_else(|| dir.join("os-downloads"));
        let out = resolve_destination_with_reserved(
            target.to_str().unwrap(),
            &os_dl.join("a.pdf"),
            None,
            Some(&os_dl),
            &HashSet::new(),
        );
        assert_eq!(out, normalize_path(&target.join("a.pdf")));
        assert!(target.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn does_not_overwrite_existing_files() {
        let dir = temp_dir("dup");
        std::fs::write(dir.join("a.tar.gz"), b"x").unwrap();
        std::fs::write(dir.join("a (1).tar.gz"), b"x").unwrap();
        let out = resolve_destination(dir.to_str().unwrap(), Path::new("a.tar.gz"));
        assert_eq!(out, normalize_path(&dir.join("a (2).tar.gz")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn redirects_os_downloads_but_preserves_explicit_save_as_folder() {
        let dir = temp_dir("saveas-root");
        let configured = dir.join("configured");
        let os_dl = dir.join("os-downloads");
        let save_as = temp_dir("saveas");
        std::fs::create_dir_all(&os_dl).unwrap();

        let tracker = DownloadTracker::default();
        // OS Downloads path redirects into configured folder and honors Content-Disposition name.
        let (id1, out_os) = tracker.reserve_destination_with_os_dir(
            configured.to_str().unwrap(),
            &os_dl.join("report (1).pdf"),
            Some("report.pdf"),
            Some(&os_dl),
        );
        assert_eq!(out_os, normalize_path(&configured.join("report.pdf")));

        // Explicit Save As folder (neither configured nor OS Downloads) is preserved as-is.
        let explicit_path = save_as.join("custom-name.pdf");
        let (id2, out_saveas) = tracker.reserve_destination_with_os_dir(
            configured.to_str().unwrap(),
            &explicit_path,
            Some("report.pdf"),
            Some(&os_dl),
        );
        assert_eq!(out_saveas, normalize_path(&explicit_path));

        let _ = tracker.ended(&id1, None, false);
        let _ = tracker.ended(&id2, None, false);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&save_as);
    }

    #[test]
    fn falls_back_to_the_proposed_path() {
        let proposed = Path::new("/d/a.pdf");
        assert_eq!(resolve_destination("", proposed), normalize_path(proposed));
        assert_eq!(
            resolve_destination("relative/dir", proposed),
            normalize_path(proposed)
        );
    }

    #[test]
    fn tracker_names_files_and_limits_open_to_its_own() {
        let tracker = DownloadTracker::default();
        let dir = temp_dir("track");
        let proposed = dir.join("a.pdf");
        let (id, path) = tracker.reserve_destination("", &proposed, None);
        assert_eq!(path, normalize_path(&proposed));
        assert_eq!(tracker.ended(&id, None, true), Some(path.clone()));
        assert!(tracker.is_known(&path));
        assert!(!tracker.is_known(&dir.join("other.exe")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_reservations_never_collide_and_release_on_end() {
        let tracker = DownloadTracker::default();
        let dir = temp_dir("concurrent");
        let dir_str = dir.to_str().unwrap();

        let (id1, p1) = tracker.reserve_destination(dir_str, Path::new("dup (1).bin"), Some("dup.bin"));
        let (id2, p2) = tracker.reserve_destination(dir_str, Path::new("dup (2).bin"), Some("dup.bin"));
        assert_eq!(p1, normalize_path(&dir.join("dup.bin")));
        assert_eq!(p2, normalize_path(&dir.join("dup (1).bin")));

        // Canceling or failing the first download releases its reservation.
        assert_eq!(tracker.ended(&id1, None, false), Some(p1.clone()));
        assert!(!tracker.is_known(&p1));

        let (id3, p3) = tracker.reserve_destination(dir_str, Path::new("dup.bin"), None);
        assert_eq!(p3, p1);

        let _ = tracker.ended(&id2, None, true);
        let _ = tracker.ended(&id3, None, true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_content_disposition_filenames() {
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=\"report final.pdf\""),
            Some("report final.pdf".to_owned())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=plain.zip; size=10"),
            Some("plain.zip".to_owned())
        );
        assert_eq!(
            parse_content_disposition_filename(
                "attachment; filename=\"fallback.txt\"; filename*=UTF-8''my%20file%2B1.txt"
            ),
            Some("my file+1.txt".to_owned())
        );
        assert_eq!(
            parse_content_disposition_filename("attachment; filename=\"../../etc/passwd\""),
            Some("passwd".to_owned())
        );
    }

    #[test]
    fn pairs_url_mapped_downloads_in_fifo_order() {
        let tracker = DownloadTracker::default();
        let dir = temp_dir("fifo");
        let dir_str = dir.to_str().unwrap();
        let (id1, p1) = tracker.reserve_destination(dir_str, Path::new("same.bin"), None);
        tracker.record_url_mapping("https://x/same.bin", &id1, &p1);
        let (id2, p2) = tracker.reserve_destination(dir_str, Path::new("same.bin"), None);
        tracker.record_url_mapping("https://x/same.bin", &id2, &p2);

        assert_ne!(p1, p2);
        let (ended_id1, ended_p1) = tracker.ended_by_url("https://x/same.bin", None, true);
        let (ended_id2, ended_p2) = tracker.ended_by_url("https://x/same.bin", None, true);
        assert_eq!(ended_id1, id1);
        assert_eq!(ended_p1, Some(p1));
        assert_eq!(ended_id2, id2);
        assert_eq!(ended_p2, Some(p2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
