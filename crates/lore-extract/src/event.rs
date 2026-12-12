/// One line of the sidecar's JSONL protocol.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ExtractEvent {
    Start {
        pages: u32,
        backend: String,
        #[serde(default)]
        tool: Option<String>,
    },
    Progress {
        page: u32,
        total: u32,
    },
    /// Keep-alive from long conversions; carries no progress information.
    Heartbeat,
    Warn {
        #[serde(default)]
        page: Option<u32>,
        code: String,
        message: String,
    },
    Done {
        pages: u32,
        chars: u64,
        images: u32,
        markdown: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        needs_ocr: u32,
        #[serde(default)]
        tool: Option<String>,
    },
    Error {
        message: String,
    },
}

impl ExtractEvent {
    pub fn parse(line: &str) -> Option<Self> {
        serde_json::from_str(line.trim()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_each_variant() {
        assert!(matches!(
            ExtractEvent::parse(
                r#"{"event":"start","pages":312,"backend":"pymupdf","tool":"pymupdf 1.26"}"#
            ),
            Some(ExtractEvent::Start { pages: 312, .. })
        ));
        assert!(matches!(
            ExtractEvent::parse(r#"{"event":"progress","page":17,"total":312}"#),
            Some(ExtractEvent::Progress {
                page: 17,
                total: 312
            })
        ));
        assert!(matches!(
            ExtractEvent::parse(r#"{"event":"heartbeat"}"#),
            Some(ExtractEvent::Heartbeat)
        ));
        assert!(matches!(
            ExtractEvent::parse(r#"{"event":"warn","page":88,"code":"no_text","message":"x"}"#),
            Some(ExtractEvent::Warn { page: Some(88), .. })
        ));
        assert!(matches!(
            ExtractEvent::parse(
                r#"{"event":"done","pages":3,"chars":1000,"images":3,"markdown":"book.md"}"#
            ),
            Some(ExtractEvent::Done {
                pages: 3,
                chars: 1000,
                ..
            })
        ));
        assert!(matches!(
            ExtractEvent::parse(r#"{"event":"error","message":"boom"}"#),
            Some(ExtractEvent::Error { .. })
        ));
    }

    #[test]
    fn ignores_non_json_output() {
        assert!(ExtractEvent::parse("Extracting pages...").is_none());
        assert!(ExtractEvent::parse("").is_none());
    }

    #[test]
    fn tolerates_unknown_fields() {
        let event = ExtractEvent::parse(
            r#"{"event":"done","pages":1,"chars":2,"images":0,"markdown":"book.md","future_field":42}"#,
        );
        assert!(event.is_some());
    }
}
