use super::*;

pub(super) fn collect_folder_sources(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > 8 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(&path, depth + 1, out);
            } else if lore_core::SourceFormat::from_path(&path).is_ok() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, 0, &mut out);
    out
}

pub(super) fn default_upload_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled")
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn parse_page_range(value: &str) -> Result<Option<(u32, u32)>, String> {
    let value = value.trim().to_lowercase().replace(['–', '—', '−'], "-");
    let value = value.trim();
    if value.is_empty()
        || matches!(
            value,
            "*" | "all" | "all pages" | "all-pages" | "alle" | "alle seiten" | "everything"
        )
    {
        return Ok(None);
    }
    let value = ["pages", "page", "seiten", "seite", "p."]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))
        .unwrap_or(value)
        .trim();
    if value.is_empty() {
        return Ok(None);
    }
    let (first, last) = match value.split_once('-') {
        Some((first, last)) => {
            let first = first
                .trim()
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            let last = last
                .trim()
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            (first, last)
        }
        None => {
            let page = value
                .parse::<u32>()
                .map_err(|_| "Pages must look like 1-24".to_string())?;
            (page, page)
        }
    };
    if first == 0 || last < first {
        return Err("Pages must look like 1-24".to_string());
    }
    Ok(Some((first, last)))
}

pub(crate) fn mod_key() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

pub(crate) fn parse_book_pages(text: &str) -> Vec<(u32, String)> {
    let mut pages = Vec::new();
    let mut current: Option<(u32, String)> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        let marker = trimmed
            .strip_prefix(lore_core::chunk::PAGE_MARKER_PREFIX)
            .and_then(|rest| rest.strip_suffix(lore_core::chunk::PAGE_MARKER_SUFFIX));
        if let Some(number) = marker.and_then(|number| number.trim().parse::<u32>().ok()) {
            if let Some((page, body)) = current.take() {
                pages.push((page, body.trim().to_string()));
            }
            current = Some((number, String::new()));
        } else if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some((page, body)) = current {
        pages.push((page, body.trim().to_string()));
    }
    pages
}

pub(crate) fn read_printed_pages(book_dir: &Path) -> lore_core::Result<HashMap<u32, String>> {
    let path = book_dir.join("meta.json");
    if !path.exists() {
        return Ok(HashMap::new());
    }
    let text = std::fs::read_to_string(path)?;
    let meta = serde_json::from_str::<serde_json::Value>(&text)?;
    let mut printed = HashMap::new();
    if let Some(labels) = meta.get("page_labels").and_then(|value| value.as_array()) {
        for label in labels {
            let Some(page) = label.get("page").and_then(|value| value.as_u64()) else {
                continue;
            };
            let Some(number) = label.get("printed_page").and_then(|value| value.as_str()) else {
                continue;
            };
            printed.insert(page as u32, number.to_string());
        }
    }
    Ok(printed)
}

pub(crate) fn plural(count: usize, singular: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {singular}s")
    }
}

pub(crate) fn probe_summary(sidecar: &Sidecar) -> Option<String> {
    match sidecar.probe() {
        Ok(probe) => {
            let languages: Vec<&str> = probe
                .ocr_languages
                .iter()
                .map(String::as_str)
                .filter(|lang| *lang != "osd")
                .collect();
            let ocr = if !probe.ocr {
                "not installed".to_string()
            } else if languages.contains(&"deu") {
                format!("ready ({})", languages.join(", "))
            } else {
                "ready, German pack missing".to_string()
            };
            Some(format!(
                "Python {} · PyMuPDF {} · OCR {}",
                probe.python,
                probe.pymupdf.unwrap_or_else(|| "missing".to_string()),
                ocr
            ))
        }
        Err(error) => Some(format!("probe failed: {error}")),
    }
}

pub(crate) fn short_path(path: &Path) -> String {
    let mut parts: Vec<String> = path
        .components()
        .rev()
        .take(2)
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();
    parts.reverse();
    parts.join("/")
}

pub(super) fn load_brand_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = include_bytes!("../../assets/lore.png");
    let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = decoded.to_rgba8();
    let (w, h) = rgba.dimensions();
    let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
    Some(ctx.load_texture("lore-brand-icon", image, egui::TextureOptions::LINEAR))
}

pub(super) fn today_iso_date() -> String {
    lore_core::model::now().chars().take(10).collect()
}

pub(crate) fn sanitize_folder_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .trim_matches('.')
        .chars()
        .map(|ch| match ch {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            ch if ch.is_control() => '-',
            other => other,
        })
        .collect();
    cleaned.trim().trim_matches('.').to_string()
}

pub(crate) fn suggested_bundle_name(
    book: Option<&str>,
    subject: Option<&str>,
    grade: Option<u8>,
    date: &str,
) -> String {
    let scope = if let Some(slug) = book.filter(|s| !s.trim().is_empty()) {
        lore_core::vault::slugify(slug)
    } else if let Some(subject) = subject.filter(|s| !s.trim().is_empty()) {
        let base = lore_core::vault::slugify(subject);
        match grade {
            Some(g) => format!("{base}-grade-{g}"),
            None => base,
        }
    } else {
        "vault".to_string()
    };
    if date.trim().is_empty() {
        format!("lore-bundle-{scope}")
    } else {
        format!("lore-bundle-{scope}-{date}")
    }
}

pub(crate) fn resolve_export_path(base: &Path, folder_name: &str) -> PathBuf {
    let clean = sanitize_folder_name(folder_name);
    if clean.is_empty() {
        base.to_path_buf()
    } else {
        base.join(clean)
    }
}

pub(super) fn is_non_empty_dir(path: &Path) -> bool {
    std::fs::read_dir(path)
        .map(|mut entries| entries.next().is_some())
        .unwrap_or(false)
}

#[cfg(test)]
pub(crate) fn numbered_batch_title(
    base: Option<&str>,
    index: usize,
    total: usize,
) -> Option<String> {
    let trimmed = base.map(str::trim).filter(|s| !s.is_empty())?;
    if total > 1 {
        Some(format!("{trimmed} ({})", index + 1))
    } else {
        Some(trimmed.to_string())
    }
}

pub(super) fn inspect_bundle_collisions(
    bundle_dir: &Path,
    vault: &Vault,
) -> std::result::Result<(lore_core::Manifest, Vec<String>), String> {
    let manifest_path = bundle_dir.join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).map_err(|error| {
        format!(
            "Not a Lore bundle (missing manifest.json in {}): {error}",
            bundle_dir.display()
        )
    })?;
    let manifest: lore_core::Manifest = serde_json::from_str(&text)
        .map_err(|error| format!("Invalid bundle manifest.json: {error}"))?;
    if !(1..=lore_core::BUNDLE_SCHEMA_VERSION).contains(&manifest.schema_version)
        || manifest.bundle_type != "lore-vault-bundle"
    {
        return Err(format!(
            "Unsupported bundle schema/type: v{} ({})",
            manifest.schema_version, manifest.bundle_type
        ));
    }
    let books_dir = bundle_dir.join("books");
    let mut collisions = Vec::new();
    if let Ok(entries) = std::fs::read_dir(books_dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let slug = entry.file_name().to_string_lossy().to_string();
                if !slug.is_empty() && vault.book_dir(&slug).exists() {
                    collisions.push(slug);
                }
            }
        }
    }
    collisions.sort();
    Ok((manifest, collisions))
}

/// Open a file (for example the vault's `source.pdf`) in the operating
/// system's default application. Used by the search hit’s “PDF öffnen” /
/// “Datei öffnen” button; the path is always resolved inside the vault.
pub(crate) fn open_file(path: &Path) -> std::result::Result<(), String> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let path = normalize_windows_path(path);
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as usize) <= 32 {
            return Err(format!(
                "Could not open {} with the default application",
                path.display()
            ));
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open {}: {error}", path.display()))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("Could not open {}: {error}", path.display()))
    }
}

pub(crate) fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let path = normalize_windows_path(path);
        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as usize) <= 32 {
            // No handler for this file type; fall back to showing it in Explorer.
            let _ = std::process::Command::new("explorer").arg(&path).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

/// Explorer treats `/` in arguments as switches, so forward-slash paths (such as
/// figure paths stored in vault JSON) must be normalised to backslashes first.
#[cfg(target_os = "windows")]
pub(super) fn normalize_windows_path(path: &Path) -> PathBuf {
    use std::path::Component;

    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    absolute
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect()
}
