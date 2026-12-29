use super::*;

impl Store {
    // -------------------------------------------------------------- figures

    pub(super) fn figure_provenance_column(&self) -> &str {
        if self.figure_provenance {
            "provenance"
        } else {
            "'{}'"
        }
    }

    pub(super) fn figure_revisions_column(&self) -> &str {
        if self.figure_revisions {
            "revisions"
        } else {
            "'[]'"
        }
    }

    pub(super) fn chunk_block_ids_column(&self) -> &str {
        if self.chunk_block_ids {
            "block_ids"
        } else {
            "'[]'"
        }
    }

    /// SQL expression for a chunk's canonical role. Read-only access to an
    /// older cache without the role column behaves as all-main until migrated.
    pub(super) fn chunk_role_column(&self) -> &'static str {
        if self.chunk_roles { "c.role" } else { "'main'" }
    }

    pub fn replace_figures(&self, book_id: i64, figures: &[FigureRow]) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM figures WHERE book_id = ?1", params![book_id])?;

        {
            let mut stmt = tx.prepare_cached(
                r#"INSERT INTO figures
                   (book_id, figure_id, page, path, width, height, caption, ai_draft, revisions, reviewed, ai_generated, provenance)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)"#,
            )?;
            for figure in figures {
                stmt.execute(params![
                    book_id,
                    figure.figure_id,
                    figure.page,
                    figure.path,
                    figure.width,
                    figure.height,
                    figure.caption,
                    figure.ai_draft,
                    serde_json::to_string(&figure.revisions)?,
                    figure.reviewed as i32,
                    figure.ai_generated as i32,
                    serde_json::to_string(&figure.provenance)?,
                ])?;
            }
        }

        tx.commit()?;
        let descriptions = self.existing_media_descriptions(book_id)?;
        self.sync_media_fts(book_id, &descriptions)?;
        Ok(figures.len())
    }

    /// Approved description overlays already in `media_fts`. Figure caption
    /// updates and metadata edits use this so they never drop reviewed media
    /// descriptions while refreshing captions/title/subject.
    pub(super) fn existing_media_descriptions(
        &self,
        book_id: i64,
    ) -> Result<Vec<crate::MediaDescription>> {
        if !self.media_fts {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT media_id, description FROM media_fts
             WHERE book_id = ?1 AND trim(description) <> ''",
        )?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(crate::MediaDescription {
                media_id: row.get(0)?,
                text: row.get(1)?,
                reviewed: true,
                ..Default::default()
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Synchronize `media_fts` for `book_id` with trusted figure captions and
    /// approved overlay descriptions (`reviewed = true`). Unreviewed AI drafts
    /// are excluded so search never surfaces unverified captions.
    pub fn sync_media_fts(
        &self,
        book_id: i64,
        approved_descriptions: &[crate::MediaDescription],
    ) -> Result<()> {
        if !self.media_fts {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        self.sync_media_fts_in_tx(&tx, book_id, approved_descriptions)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn sync_media_fts_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        book_id: i64,
        approved_descriptions: &[crate::MediaDescription],
    ) -> Result<()> {
        if !self.media_fts {
            return Ok(());
        }
        tx.execute("DELETE FROM media_fts WHERE book_id = ?1", params![book_id])?;

        let Some((title, subject)): Option<(String, String)> = tx
            .query_row(
                "SELECT title, subject FROM books WHERE id = ?1",
                params![book_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
        else {
            return Ok(());
        };

        let mut desc_map: HashMap<&str, &str> = HashMap::new();
        for desc in approved_descriptions {
            if desc.reviewed && !desc.text.trim().is_empty() {
                desc_map.insert(desc.media_id.as_str(), desc.text.trim());
            }
        }

        let figures: Vec<(String, u32, String, String)> = {
            let mut stmt = tx.prepare(&format!(
                "SELECT figure_id, page, COALESCE(caption, ''), {}
                 FROM figures
                 WHERE book_id = ?1 AND (ai_generated = 0 OR reviewed = 1)",
                self.figure_provenance_column()
            ))?;
            let rows = stmt.query_map(params![book_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as u32,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };

        let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (figure_id, page, caption, provenance) in figures {
            let caption_trimmed = caption.trim();
            let labels = serde_json::from_str::<crate::media::SourceProvenance>(&provenance)
                .map(|value| value.extracted_labels.join(" · "))
                .unwrap_or_default();
            let fts_caption = match (caption_trimmed.is_empty(), labels.is_empty()) {
                (false, false) => format!("{caption_trimmed} · {labels}"),
                (false, true) => caption_trimmed.to_string(),
                (true, false) => labels,
                (true, true) => String::new(),
            };
            let description = desc_map.get(figure_id.as_str()).copied().unwrap_or("");
            if fts_caption.is_empty() && description.is_empty() {
                continue;
            }
            seen_ids.insert(figure_id.clone());
            tx.execute(
                "INSERT INTO media_fts (media_id, book_id, kind, position, title, subject, caption, description)
                 VALUES (?1, ?2, 'figure', ?3, ?4, ?5, ?6, ?7)",
                params![
                    figure_id,
                    book_id,
                    page as i64,
                    title,
                    subject,
                    fts_caption,
                    description,
                ],
            )?;
        }

        for desc in approved_descriptions {
            if !desc.reviewed || desc.text.trim().is_empty() || seen_ids.contains(&desc.media_id) {
                continue;
            }
            let figure_position: Option<i64> = tx
                .query_row(
                    "SELECT page FROM figures WHERE book_id = ?1 AND figure_id = ?2",
                    params![book_id, desc.media_id],
                    |row| row.get(0),
                )
                .optional()?;
            let (kind, position) = match figure_position {
                Some(page) => ("figure", page.max(0) as u32),
                None => parse_media_id_kind_position(&desc.media_id),
            };
            tx.execute(
                "INSERT INTO media_fts (media_id, book_id, kind, position, title, subject, caption, description)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, '', ?7)",
                params![
                    desc.media_id,
                    book_id,
                    kind,
                    position as i64,
                    title,
                    subject,
                    desc.text.trim(),
                ],
            )?;
        }

        Ok(())
    }

    /// Store a caption for one figure. `ai_generated` marks text a model wrote.
    /// Fails when no indexed figure has this id: silently updating zero rows
    /// would leave figures.json and the cache out of sync.
    pub fn set_figure_caption(
        &self,
        figure_id: &str,
        caption: &str,
        ai_generated: bool,
    ) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = NULL, ai_generated = ?3, reviewed = 0 WHERE figure_id = ?1",
            params![figure_id, caption, ai_generated as i32],
        )?;
        if updated == 0 {
            return Err(CoreError::msg(format!(
                "figure {figure_id} is missing from the search index; run `lore rescan` to repair it"
            )));
        }
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Save a human-edited caption and keep the AI draft for comparison/undo.
    pub fn set_figure_edit(&self, figure_id: &str, caption: &str, ai_draft: &str) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = ?3, ai_generated = 0, reviewed = 1 WHERE figure_id = ?1",
            params![figure_id, caption, ai_draft],
        )?;
        if updated == 0 {
            return Err(CoreError::msg(format!(
                "figure {figure_id} is missing from the search index; run `lore rescan` to repair it"
            )));
        }
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Undo an edit: restore the AI draft and mark it unreviewed again.
    pub fn restore_figure_draft(&self, figure_id: &str, caption: &str) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET caption = ?2, ai_draft = NULL, ai_generated = 1, reviewed = 0 WHERE figure_id = ?1",
            params![figure_id, caption],
        )?;
        if updated == 0 {
            return Err(CoreError::msg(format!(
                "figure {figure_id} is missing from the search index; run `lore rescan` to repair it"
            )));
        }
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    /// Approve or unapprove a figure description without changing its text.
    pub fn set_figure_reviewed(&self, figure_id: &str, reviewed: bool) -> Result<usize> {
        let updated = self.conn.execute(
            "UPDATE figures SET reviewed = ?2 WHERE figure_id = ?1",
            params![figure_id, reviewed as i32],
        )?;
        if updated == 0 {
            return Err(CoreError::msg(format!(
                "figure {figure_id} is missing from the search index; run `lore rescan` to repair it"
            )));
        }
        self.sync_figure_media_fts(figure_id)?;
        Ok(updated)
    }

    fn sync_figure_media_fts(&self, figure_id: &str) -> Result<()> {
        if !self.media_fts {
            return Ok(());
        }
        let book_id: Option<i64> = self
            .conn
            .query_row(
                "SELECT book_id FROM figures WHERE figure_id = ?1",
                params![figure_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(book_id) = book_id {
            let descriptions = self.existing_media_descriptions(book_id)?;
            self.sync_media_fts(book_id, &descriptions)?;
        }
        Ok(())
    }

    pub fn figures(&self, book_id: i64) -> Result<Vec<FigureRow>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT figure_id, page, path, width, height, caption, ai_draft, reviewed, ai_generated, {}, {}
             FROM figures WHERE book_id = ?1 ORDER BY page, figure_id",
            self.figure_provenance_column(),
            self.figure_revisions_column()
        ))?;
        let rows = stmt.query_map(params![book_id], |row| {
            Ok(FigureRow {
                figure_id: row.get(0)?,
                page: row.get::<_, i64>(1)? as u32,
                path: row.get(2)?,
                width: row.get::<_, i64>(3)? as u32,
                height: row.get::<_, i64>(4)? as u32,
                caption: row.get(5)?,
                ai_draft: row.get(6)?,
                reviewed: row.get::<_, i64>(7)? != 0,
                ai_generated: row.get::<_, i64>(8)? != 0,
                provenance: json_column(row, 9)?,
                revisions: json_column(row, 10)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn figure_count(&self, book_id: i64) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM figures WHERE book_id = ?1",
            params![book_id],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }
}
