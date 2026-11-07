//! One previous version of a generated caption or summary.

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Revision {
    pub text: String,
    /// Whether this version was written by the model (as opposed to a human).
    pub ai_generated: bool,
    pub at: String,
}

impl Revision {
    pub fn now(text: String, ai_generated: bool) -> Self {
        Self {
            text,
            ai_generated,
            at: crate::model::now(),
        }
    }
}
