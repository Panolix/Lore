use super::*;

impl Store {
    pub fn fts_enabled(&self) -> bool {
        self.fts
    }

    // ---------------------------------------------------------------- books

    pub fn upsert_book(&self, book: &Book) -> Result<i64> {
        crate::source_path(Path::new("."), &book.source_file)?;
        let source_file = if book.source_file.is_empty() {
            "source.pdf"
        } else {
            &book.source_file
        };
        let stamp = now();
        let tags = serde_json::to_string(&book.tags).unwrap_or_else(|_| "[]".to_string());
        let grades = grades_csv(&book.effective_grades());
        let id = self.conn.query_row(
            r#"
            INSERT INTO books
                (slug, title, author, subject, grade, grades, language, source_sha256,
                 page_count, char_count, status, added_at, updated_at,
                  material_type, tags, extractor, source_file)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
            ON CONFLICT(slug) DO UPDATE SET
                title         = excluded.title,
                author        = excluded.author,
                subject       = excluded.subject,
                grade         = excluded.grade,
                grades        = excluded.grades,
                language      = excluded.language,
                source_sha256 = excluded.source_sha256,
                page_count    = excluded.page_count,
                char_count    = excluded.char_count,
                material_type = excluded.material_type,
                tags          = excluded.tags,
                extractor     = excluded.extractor,
                source_file   = excluded.source_file,
                updated_at    = excluded.updated_at
            RETURNING id
            "#,
            params![
                book.slug,
                book.title,
                book.author,
                book.subject,
                book.grade,
                grades,
                book.language,
                book.source_sha256,
                book.page_count,
                book.char_count as i64,
                book.status.as_str(),
                book.added_at,
                stamp,
                book.material_type,
                tags,
                book.extractor.map(Extractor::as_str),
                source_file,
            ],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(id)
    }

    pub fn list_books(&self) -> Result<Vec<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b ORDER BY b.added_at DESC, b.id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], book_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Lightweight book-id lookup for metadata filters without computing chunk/figure counts.
    pub fn matching_book_ids(
        &self,
        subject: Option<&str>,
        grade: Option<u8>,
        material_type: Option<&str>,
    ) -> Result<Vec<i64>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, subject, grade, material_type, grades FROM books")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut ids = Vec::new();
        for row in rows {
            let (id, row_subject, row_grade, row_type, row_grades) = row?;
            if subject.is_none_or(|value| row_subject.eq_ignore_ascii_case(value))
                && grade.is_none_or(|value| {
                    row_grade == Some(i64::from(value))
                        || parse_grades_csv(&row_grades).contains(&value)
                })
                && material_type.is_none_or(|value| row_type.eq_ignore_ascii_case(value))
            {
                ids.push(id);
            }
        }
        Ok(ids)
    }

    pub fn get_book(&self, id: i64) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.id = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![id], book_from_row)
            .optional()?)
    }

    pub fn find_by_sha(&self, sha: &str) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.source_sha256 = ?1 LIMIT 1");
        Ok(self
            .conn
            .query_row(&sql, params![sha], book_from_row)
            .optional()?)
    }

    pub fn find_by_slug(&self, slug: &str) -> Result<Option<Book>> {
        let columns = self.book_columns();
        let sql = format!("SELECT {columns} FROM books b WHERE b.slug = ?1");
        Ok(self
            .conn
            .query_row(&sql, params![slug], book_from_row)
            .optional()?)
    }

    pub(super) fn book_columns(&self) -> String {
        let extractor = if self.book_extractor {
            "b.extractor"
        } else {
            "NULL"
        };
        let grades = if self.book_grades { "b.grades" } else { "''" };
        format!(
            "{BOOK_COLS}, {extractor} AS extractor, {} AS source_file, {grades} AS grades",
            self.source_column()
        )
    }

    pub(super) fn source_column(&self) -> &'static str {
        if self.book_source_file {
            "b.source_file"
        } else {
            "'source.pdf'"
        }
    }

    pub fn set_book_extractor(&self, id: i64, extractor: Option<Extractor>) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET extractor = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, extractor.map(Extractor::as_str), now()],
        )?;
        Ok(())
    }

    pub fn set_book_grades(&self, id: i64, grades: &[u8]) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET grades = ?2, updated_at = ?3 WHERE id = ?1",
            params![
                id,
                grades_csv(&crate::model::normalize_grades(grades)),
                now()
            ],
        )?;
        Ok(())
    }

    /// Upgrade vaults from the single-grade era: a title such as
    /// `Entdecken und Verstehen 9/10` is confident enough to fill `grades`.
    /// Only runs for rows that have no explicit grade list yet.
    pub(super) fn backfill_inferred_grades(&self) -> Result<()> {
        let rows: Vec<(i64, String, Option<u8>)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, title, grade FROM books WHERE grades = ''")?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<u8>>(2)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, title, grade) in rows {
            let mut grades = crate::model::infer_grades_from_category(&title);
            if grades.len() < 2 {
                continue;
            }
            if let Some(grade) = grade
                && !grades.contains(&grade)
            {
                grades.push(grade);
            }
            let grades = crate::model::normalize_grades(&grades);
            let primary = grades.first().copied().or(grade);
            self.conn.execute(
                "UPDATE books SET grade = ?2, grades = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, primary, grades_csv(&grades), now()],
            )?;
        }
        Ok(())
    }

    /// Fill an empty subject only when the title contains an unambiguous
    /// subject word. Unknown titles stay empty rather than being mislabelled.
    pub(super) fn backfill_inferred_subjects(&self) -> Result<()> {
        let rows: Vec<(i64, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT id, title FROM books WHERE subject = ''")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (id, title) in rows {
            if let Some(subject) = crate::model::infer_subject(&title) {
                self.conn.execute(
                    "UPDATE books SET subject = ?2, updated_at = ?3 WHERE id = ?1",
                    params![id, subject, now()],
                )?;
            }
        }
        Ok(())
    }

    pub fn set_book_status(&self, id: i64, status: BookStatus) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET status = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, status.as_str(), now()],
        )?;
        Ok(())
    }

    pub fn set_book_extracted(&self, id: i64, pages: u32, chars: u64) -> Result<()> {
        self.conn.execute(
            r#"UPDATE books
               SET page_count = ?2, char_count = ?3, status = ?4, updated_at = ?5
               WHERE id = ?1"#,
            params![
                id,
                pages,
                chars as i64,
                BookStatus::Extracted.as_str(),
                now()
            ],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_book_meta(
        &self,
        id: i64,
        title: &str,
        subject: &str,
        grade: Option<u8>,
        language: &str,
        material_type: &str,
        tags: &[String],
    ) -> Result<()> {
        let grades: Vec<u8> = grade.into_iter().collect();
        self.update_book_meta_with_grades(
            id,
            title,
            subject,
            grade,
            &grades,
            language,
            material_type,
            tags,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_book_meta_with_grades(
        &self,
        id: i64,
        title: &str,
        subject: &str,
        grade: Option<u8>,
        grades: &[u8],
        language: &str,
        material_type: &str,
        tags: &[String],
    ) -> Result<()> {
        let tags = serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string());
        let grades = grades_csv(&crate::model::normalize_grades(grades));
        self.conn.execute(
            r#"UPDATE books
               SET title = ?2, subject = ?3, grade = ?4, grades = ?5, language = ?6,
                   material_type = ?7, tags = ?8, updated_at = ?9
               WHERE id = ?1"#,
            params![
                id,
                title,
                subject,
                grade,
                grades,
                language,
                material_type,
                tags,
                now()
            ],
        )?;

        // `chunks_fts` copies title and subject at chunk time, so a metadata
        // edit must refresh the rows for this book immediately.
        if self.fts {
            self.conn.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_fts
                       (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                          b.tags, c.exercise_label
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        if self.trigram_fts {
            self.conn.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_trigram_fts
                       (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                          b.tags, c.exercise_label
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        if self.media_fts {
            let descriptions = self.existing_media_descriptions(id)?;
            self.sync_media_fts(id, &descriptions)?;
        }
        Ok(())
    }

    /// Replace the auto tags for one material.
    pub fn set_book_tags(&self, id: i64, tags: &[String]) -> Result<()> {
        let tags = serde_json::to_string(tags).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE books SET tags = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, tags, now()],
        )?;
        // Tags are indexed in chunk FTS columns; refresh this book immediately.
        if self.fts {
            self.conn.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_fts
                       (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                          b.tags, c.exercise_label
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        if self.trigram_fts {
            self.conn.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
            self.conn.execute(
                r#"INSERT INTO chunks_trigram_fts
                       (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                          b.tags, c.exercise_label
                   FROM chunks c JOIN books b ON b.id = c.book_id
                   WHERE c.book_id = ?1"#,
                params![id],
            )?;
        }
        Ok(())
    }

    /// Set the language after extraction when the user left it on auto.
    pub fn set_book_language(&self, id: i64, language: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET language = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, language, now()],
        )?;
        Ok(())
    }

    pub fn delete_book(&self, id: i64) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        if self.fts {
            tx.execute(
                "DELETE FROM chunks_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
        }
        if self.trigram_fts {
            tx.execute(
                "DELETE FROM chunks_trigram_fts WHERE chunk_id IN (SELECT chunk_id FROM chunks WHERE book_id = ?1)",
                params![id],
            )?;
        }
        if self.media_fts {
            tx.execute("DELETE FROM media_fts WHERE book_id = ?1", params![id])?;
        }
        tx.execute("DELETE FROM books WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn stats(&self) -> Result<Stats> {
        let mut stats = Stats::default();
        let mut stmt = self
            .conn
            .prepare("SELECT status, COUNT(*) FROM books GROUP BY status")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        for row in rows {
            let (status, count) = row?;
            stats.total += count;
            match status.as_str() {
                "ready" => stats.ready += count,
                "working" => stats.working += count,
                "failed" => stats.failed += count,
                _ => {}
            }
        }

        stats.chunks = self
            .conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;
        stats.figures = self
            .conn
            .query_row("SELECT COUNT(*) FROM figures", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;
        stats.embeddings = self
            .conn
            .query_row("SELECT COUNT(*) FROM embeddings", [], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap_or(0) as usize;

        Ok(stats)
    }
}
