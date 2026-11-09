//! Supported source formats and honest, format-specific citation positions.
use crate::{CoreError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub const SOURCE_EXTENSIONS: &[&str] = &[
    "pdf", "docx", "pptx", "png", "jpg", "jpeg", "tif", "tiff", "bmp",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceFormat {
    #[default]
    Pdf,
    Docx,
    Pptx,
    Image,
}

impl SourceFormat {
    pub fn from_path(path: &Path) -> Result<Self> {
        match path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "pdf" => Ok(Self::Pdf),
            "docx" => Ok(Self::Docx),
            "pptx" => Ok(Self::Pptx),
            "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" => Ok(Self::Image),
            _ => Err(CoreError::msg(
                "Unsupported material format. Choose PDF, DOCX, PPTX, PNG, JPEG, TIFF or BMP.",
            )),
        }
    }
    pub fn position_name(self) -> &'static str {
        match self {
            Self::Pdf => "page",
            Self::Docx => "section",
            Self::Pptx => "slide",
            Self::Image => "image",
        }
    }
    pub fn position_plural(self) -> &'static str {
        match self {
            Self::Pdf => "pages",
            Self::Docx => "sections",
            Self::Pptx => "slides",
            Self::Image => "images",
        }
    }
    pub fn location(self, positions: &str, printed: Option<&str>) -> SourceLocation {
        SourceLocation {
            format: self,
            kind: self.position_name().into(),
            positions: positions.into(),
            printed_pages: if self == Self::Pdf {
                printed.map(str::to_string)
            } else {
                None
            },
        }
    }
    pub fn citation_label(self, positions: &str, printed: Option<&str>) -> String {
        if self == Self::Pdf {
            match printed {
                Some(printed) => format!("printed p.{printed} · scan p.{positions}"),
                None => format!("scan p.{positions}"),
            }
        } else {
            format!("{} {positions}", self.position_name())
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    pub format: SourceFormat,
    /// Word section positions are extraction/document order, not physical pages.
    pub kind: String,
    pub positions: String,
    pub printed_pages: Option<String>,
}

pub fn source_filename(path: &Path) -> Result<String> {
    SourceFormat::from_path(path)?;
    Ok(format!(
        "source.{}",
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
    ))
}

pub fn source_path(book_dir: &Path, name: &str) -> Result<PathBuf> {
    let name = if name.is_empty() { "source.pdf" } else { name };
    let mut components = Path::new(name).components();
    if !matches!(components.next(), Some(Component::Normal(_)))
        || components.next().is_some()
        || name.contains(['/', '\\', ':'])
    {
        return Err(CoreError::msg(
            "Source filename must be a single safe filename inside the material folder",
        ));
    }
    SourceFormat::from_path(Path::new(name))?;
    Ok(book_dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn supports_formats_without_disguising_office_files_as_pdf() {
        for name in [
            "BOOK.PDF",
            "Sheet.docx",
            "Slides.pptx",
            "Photo.JPEG",
            "scan.tiff",
            "map.bmp",
        ] {
            assert!(SourceFormat::from_path(Path::new(name)).is_ok());
            assert!(
                source_filename(Path::new(name))
                    .unwrap()
                    .starts_with("source.")
            );
        }
        assert!(SourceFormat::from_path(Path::new("legacy.doc")).is_err());
    }
    #[test]
    fn word_and_slides_never_claim_printed_pdf_pages() {
        let word = SourceFormat::Docx.location("2-3", Some("56"));
        assert_eq!(word.kind, "section");
        assert!(word.printed_pages.is_none());
        assert_eq!(SourceFormat::Pptx.citation_label("2", None), "slide 2");
    }
    #[test]
    fn rejects_external_source_paths_and_keeps_legacy_default() {
        let dir = Path::new("material");
        for name in [
            "../private.pdf",
            "C:\\private.pdf",
            "/private.pdf",
            "folder/file.docx",
        ] {
            assert!(source_path(dir, name).is_err());
        }
        assert_eq!(source_path(dir, "").unwrap(), dir.join("source.pdf"));
    }
}
