use super::*;

impl Store {
    // ------------------------------------------------------------ embeddings

    pub fn book_embeddings_map(
        &self,
        book_id: i64,
        model: &str,
    ) -> Result<HashMap<String, StoredEmbedding>> {
        let mut stmt = self.conn.prepare(
            "SELECT chunk_id, text_hash, input_hash, vector
             FROM embeddings
             WHERE book_id = ?1 AND model = ?2 AND text_hash != '' AND input_hash != ''",
        )?;
        let rows = stmt.query_map(params![book_id, model], |row| {
            let chunk_id: String = row.get(0)?;
            Ok((
                chunk_id,
                StoredEmbedding {
                    text_hash: row.get(1)?,
                    input_hash: row.get(2)?,
                    vector: blob_to_vector(&row.get::<_, Vec<u8>>(3)?),
                },
            ))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (chunk_id, pair) = row?;
            map.insert(chunk_id, pair);
        }
        Ok(map)
    }

    /// SQL predicate that is true only for embedding rows whose passage text,
    /// book title and effective context still match the model input they were
    /// generated for.
    pub(super) fn embedding_fresh_condition(&self) -> &'static str {
        if self.embedding_input_hash {
            "e.input_hash != '' AND (e.text_hash = '' OR e.text_hash = c.text_hash) AND e.embed_title = b.title AND e.embed_context = CASE WHEN TRIM(COALESCE(c.chapter, '')) = '' THEN TRIM(COALESCE(c.section, '')) WHEN TRIM(COALESCE(c.section, '')) = '' THEN TRIM(COALESCE(c.chapter, '')) WHEN TRIM(c.chapter) = TRIM(c.section) THEN TRIM(c.chapter) ELSE TRIM(c.chapter) || ' — ' || TRIM(c.section) END"
        } else {
            // Read-only access to a cache created before input fingerprints:
            // keep the legacy passage-hash behavior without writing migrations.
            "(e.text_hash = '' OR e.text_hash = c.text_hash)"
        }
    }

    /// Explicit legacy-vector migration: baseline existing vectors against the
    /// current title/context/text input when their passage hash still matches.
    /// This keeps legacy semantic indexes usable without running the model.
    pub(super) fn backfill_embedding_inputs(&self) -> Result<()> {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(String, String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT e.chunk_id, b.title, CASE WHEN TRIM(COALESCE(c.chapter, '')) = '' THEN TRIM(COALESCE(c.section, '')) WHEN TRIM(COALESCE(c.section, '')) = '' THEN TRIM(COALESCE(c.chapter, '')) WHEN TRIM(c.chapter) = TRIM(c.section) THEN TRIM(c.chapter) ELSE TRIM(c.chapter) || ' — ' || TRIM(c.section) END, c.text
                 FROM embeddings e
                 JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
                 JOIN books b ON b.id = e.book_id
                 WHERE e.input_hash = '' AND (e.text_hash = '' OR e.text_hash = c.text_hash)",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        for (chunk_id, title, context, text) in rows {
            let input_hash = crate::chunk::embedding_input_hash(&title, &context, &text);
            tx.execute(
                "UPDATE embeddings
                 SET input_hash = ?2, embed_title = ?3, embed_context = ?4
                 WHERE chunk_id = ?1",
                params![chunk_id, input_hash, title, context],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn replace_embeddings(
        &self,
        book_id: i64,
        model: &str,
        dim: u32,
        vectors: &[(String, String, Vec<f32>)],
    ) -> Result<usize> {
        self.replace_embeddings_checked(book_id, model, dim, vectors, None)
    }

    /// Check the original model inputs inside the write transaction, after
    /// inference. A concurrent edit must never relabel the returned vectors.
    pub fn replace_embeddings_checked(
        &self,
        book_id: i64,
        model: &str,
        dim: u32,
        vectors: &[(String, String, Vec<f32>)],
        expected_inputs: Option<&[String]>,
    ) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let title: String = tx.query_row(
            "SELECT title FROM books WHERE id = ?1",
            params![book_id],
            |row| row.get(0),
        )?;
        #[allow(clippy::type_complexity)]
        let chunks: HashMap<String, (Option<String>, Option<String>, String)> = {
            let mut stmt = tx.prepare(
                "SELECT chunk_id, chapter, section, text FROM chunks WHERE book_id = ?1",
            )?;
            let rows = stmt.query_map(params![book_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    (row.get(1)?, row.get(2)?, row.get(3)?),
                ))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (chunk_id, _, vector) in vectors {
            if !chunks.contains_key(chunk_id) {
                return Err(CoreError::msg(format!(
                    "embedding chunk {chunk_id} does not belong to material {book_id}"
                )));
            }
            if vector.len() != dim as usize {
                return Err(CoreError::msg(format!(
                    "embedding dimension mismatch for {chunk_id}: {} vs {dim}",
                    vector.len()
                )));
            }
        }
        // `embeddings.chunk_id` is globally unique, so a material keeps vectors
        // for one embedding model at a time.
        tx.execute(
            "DELETE FROM embeddings WHERE book_id = ?1",
            params![book_id],
        )?;

        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO embeddings
                    (chunk_id, book_id, model, dim, vector, text_hash, input_hash, embed_title, embed_context)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (index, (chunk_id, text_hash, vector)) in vectors.iter().enumerate() {
                let Some((chapter, section, text)) = chunks.get(chunk_id) else {
                    return Err(CoreError::msg(format!("missing chunk {chunk_id}")));
                };
                let context =
                    crate::chunk::embedding_context(chapter.as_deref(), section.as_deref());
                let input_hash = crate::chunk::embedding_input_hash(&title, &context, text);
                if expected_inputs.is_some_and(|expected| {
                    expected.get(index) != Some(&input_hash) || expected.len() != chunks.len()
                }) {
                    return Err(CoreError::msg(
                        "material changed during embedding; retry indexing",
                    ));
                }
                stmt.execute(params![
                    chunk_id,
                    book_id,
                    model,
                    dim,
                    vector_to_blob(vector),
                    text_hash,
                    input_hash,
                    title,
                    context
                ])?;
            }
        }

        tx.commit()?;
        let _ = self.conn.execute_batch("PRAGMA optimize;");
        Ok(vectors.len())
    }

    /// Drop vectors whose chunk no longer exists. Returns the number removed.
    pub fn prune_embeddings(&self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM embeddings
             WHERE chunk_id NOT IN (SELECT chunk_id FROM chunks)",
            [],
        )?)
    }

    pub fn orphan_embedding_count(&self) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM embeddings
             WHERE chunk_id NOT IN (SELECT chunk_id FROM chunks)",
            [],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    pub fn vacuum(&self) -> Result<()> {
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn embedding_count(&self, book_id: i64) -> Result<usize> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM embeddings WHERE book_id = ?1",
            params![book_id],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    /// Current vectors in the selected model space, never vectors from another
    /// model or units whose text changed after embedding.
    pub fn model_embedding_count(&self, model: &str) -> Result<usize> {
        self.scoped_model_embedding_count(model, &SearchFilters::default())
    }

    /// Current vectors per book under `model`, one grouped aggregate query
    /// instead of one count per book. Used to plan a full index build without
    /// running N queries on the UI thread.
    pub fn model_embedding_counts(
        &self,
        model: &str,
    ) -> Result<std::collections::HashMap<i64, usize>> {
        let sql = format!(
            "SELECT c.book_id, COUNT(*)
             FROM embeddings e
             JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
             JOIN books b ON b.id = e.book_id
             WHERE e.model = ?1 AND {}
             GROUP BY c.book_id",
            self.embedding_fresh_condition()
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![model], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)? as usize))
        })?;
        let mut counts = std::collections::HashMap::new();
        for row in rows {
            let (book_id, count) = row?;
            counts.insert(book_id, count);
        }
        Ok(counts)
    }

    /// Whether at least one current vector exists for `filters`. Uses EXISTS
    /// so availability checks exit on the first matching row instead of
    /// aggregating every candidate vector.
    pub fn scoped_model_embedding_exists(
        &self,
        model: &str,
        filters: &SearchFilters,
    ) -> Result<bool> {
        if filters.is_empty_book_set() {
            return Ok(false);
        }
        let sql = format!(
            "SELECT EXISTS(
                SELECT 1 FROM embeddings e
                JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
                JOIN books b ON b.id = e.book_id
                WHERE e.model = ?1 AND {}
                  AND (?2 IS NULL OR e.book_id = ?2)
                  AND (?3 IS NULL OR c.kind = ?3)
                  AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))
            )",
            self.embedding_fresh_condition()
        );
        let exists: i64 = self.conn.query_row(
            &sql,
            params![
                model,
                filters.book_id,
                filters.kind,
                filters.book_ids_json()?
            ],
            |row| row.get(0),
        )?;
        Ok(exists != 0)
    }

    pub fn scoped_model_embedding_count(
        &self,
        model: &str,
        filters: &SearchFilters,
    ) -> Result<usize> {
        if filters.is_empty_book_set() {
            return Ok(0);
        }
        let sql = format!(
            "SELECT COUNT(*) FROM embeddings e
             JOIN chunks c ON c.chunk_id = e.chunk_id AND c.book_id = e.book_id
             JOIN books b ON b.id = e.book_id
             WHERE e.model = ?1 AND {}
               AND (?2 IS NULL OR e.book_id = ?2)
               AND (?3 IS NULL OR c.kind = ?3)
               AND (?4 IS NULL OR e.book_id IN (SELECT value FROM json_each(?4)))",
            self.embedding_fresh_condition()
        );
        Ok(self.conn.query_row(
            &sql,
            params![
                model,
                filters.book_id,
                filters.kind,
                filters.book_ids_json()?
            ],
            |row| row.get::<_, i64>(0),
        )? as usize)
    }

    pub(super) fn vector_cache_signature(
        &self,
        db_path: &Path,
        model: &str,
    ) -> Result<VectorSignature> {
        let (emb_count, max_emb_rowid, chunk_count, max_chunk_id) = self.conn.query_row(
            "SELECT
                (SELECT COUNT(*) FROM embeddings WHERE model = ?1),
                (SELECT COALESCE(MAX(rowid), 0) FROM embeddings WHERE model = ?1),
                (SELECT COUNT(*) FROM chunks),
                (SELECT COALESCE(MAX(id), 0) FROM chunks)",
            params![model],
            |row| {
                Ok((
                    row.get::<_, i64>(0)? as usize,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)? as usize,
                    row.get::<_, i64>(3)?,
                ))
            },
        )?;
        let data_version: i64 = self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap_or(0);
        Ok(VectorSignature {
            emb_count,
            max_emb_rowid,
            chunk_count,
            max_chunk_id,
            db_stamp: path_stamp(db_path),
            wal_stamp: path_stamp(&wal_path_for(db_path)),
            data_version,
            db_change_counter: path_change_counter(db_path),
        })
    }

    pub fn embeddings_for_model(
        &self,
        model: &str,
        filters: &SearchFilters,
    ) -> Result<Vec<(SearchHit, Vec<f32>)>> {
        let sql = EMBEDDINGS_QUERY
            .replace("{role}", self.chunk_role_column())
            .replace("{source_file}", self.source_column())
            .replace("{fresh}", self.embedding_fresh_condition());
        let mut stmt = self.conn.prepare(&sql)?;

        let rows = stmt.query_map(
            params![
                model,
                filters.book_id,
                filters.kind,
                filters.book_ids_json()?
            ],
            |row| {
                let blob: Vec<u8> = row.get(13)?;
                Ok((semantic_hit_from_row(row)?, blob_to_vector(&blob)))
            },
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    #[cfg(test)]
    pub(super) fn search_semantic(
        &self,
        model: &str,
        filters: &SearchFilters,
        query: &[f32],
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        self.search_semantic_with_role_filter(
            model,
            filters,
            query,
            limit,
            filters.include_non_content,
        )
    }

    pub(super) fn search_semantic_with_role_filter(
        &self,
        model: &str,
        filters: &SearchFilters,
        query: &[f32],
        limit: usize,
        keep_non_content: bool,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let norm_a_sq: f32 = query.iter().map(|v| v * v).sum();
        // Pass 1: scan only (chunk_id, vector) to avoid reading chunk text/metadata
        // for rows that do not make the top-K heap.
        let mut stmt = self.conn.prepare(
            &EMBEDDINGS_SCAN_QUERY
                .replace("{fresh}", self.embedding_fresh_condition())
                .replace("{role}", self.chunk_role_column()),
        )?;
        let mut rows = stmt.query(params![
            model,
            filters.book_id,
            filters.kind,
            filters.book_ids_json()?,
            i64::from(keep_non_content),
        ])?;
        let mut best: BinaryHeap<ScoredChunk> = BinaryHeap::new();
        while let Some(row) = rows.next()? {
            // Borrow SQLite's current row. No owned BLOB or decoded Vec<f32>.
            let blob = row.get_ref(1)?.as_blob().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Blob,
                    Box::new(error),
                )
            })?;
            if blob.len() != query.len().saturating_mul(4) {
                continue;
            }
            let score = cosine_blob(query, norm_a_sq, blob);
            if best.len() == limit
                && let Some(worst) = best.peek()
            {
                match score.total_cmp(&worst.score) {
                    Ordering::Less => continue,
                    Ordering::Equal => {
                        let id = row.get_ref(0)?.as_str().map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                0,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?;
                        if id >= worst.chunk_id.as_str() {
                            continue;
                        }
                    }
                    Ordering::Greater => {}
                }
            }
            best.push(ScoredChunk {
                score,
                chunk_id: row.get(0)?,
            });
            if best.len() > limit {
                best.pop();
            }
        }
        self.materialize_semantic_hits(best)
    }

    pub(super) fn materialize_semantic_hits(
        &self,
        best: BinaryHeap<ScoredChunk>,
    ) -> Result<Vec<SearchHit>> {
        if best.is_empty() {
            return Ok(Vec::new());
        }

        // Pass 2: fetch full text/metadata only for the winning top-K chunk_ids.
        let ordered = best.into_sorted_vec();
        let ids: Vec<&str> = ordered
            .iter()
            .map(|candidate| candidate.chunk_id.as_str())
            .collect();
        let ids_json = serde_json::to_string(&ids)?;
        let fetch_sql = SEMANTIC_HITS_BY_IDS_QUERY
            .replace("{role}", self.chunk_role_column())
            .replace("{source_file}", self.source_column());
        let mut fetch_stmt = self.conn.prepare(&fetch_sql)?;
        let fetched = fetch_stmt.query_map(params![ids_json], semantic_hit_from_row)?;
        let mut hits_by_id = HashMap::with_capacity(ordered.len());
        for hit in fetched {
            let hit = hit?;
            hits_by_id.insert(hit.chunk_id.clone(), hit);
        }

        Ok(ordered
            .into_iter()
            .filter_map(|candidate| {
                hits_by_id.remove(&candidate.chunk_id).map(|mut hit| {
                    hit.dense_score = Some(candidate.score);
                    hit
                })
            })
            .collect())
    }

    /// BM25 + dense vectors fused with reciprocal rank fusion.
    pub fn search_hybrid(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
    ) -> Result<Vec<SearchHit>> {
        self.search_hybrid_with_floor(
            query,
            filters,
            limit,
            model,
            query_vector,
            MIN_HYBRID_DENSE_SIMILARITY,
        )
    }

    /// Hybrid search using a reusable in-memory vector cache when available.
    #[allow(clippy::too_many_arguments)]
    pub fn search_hybrid_with_cache(
        &self,
        db_path: &Path,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
        cache: &mut VectorCache,
    ) -> Result<Vec<SearchHit>> {
        if filters.is_empty_book_set() || limit == 0 {
            return Ok(Vec::new());
        }
        // Keep a wide candidate pool (at least 40) so strong title/section
        // hits ranked 16-40 by dense similarity or BM25 still enter RRF.
        let candidates = hybrid_candidate_count(limit);
        let mut keyword = self.search_with_mode(query, filters, candidates, false)?;
        let keyword_empty = keyword.is_empty();
        let Some(query_vector) = query_vector else {
            keyword.truncate(limit);
            return Ok(keyword);
        };

        let intent = crate::query_fields::query_intent(query, filters.kind.as_deref());
        let keep_non_content =
            filters.include_non_content || crate::ranking::is_reference_query(query);
        let semantic = cache.search_semantic(
            self,
            db_path,
            model,
            filters,
            query_vector,
            candidates,
            keep_non_content,
        )?;
        fuse_hybrid_results_with_intent(
            query,
            keyword,
            keyword_empty,
            semantic,
            limit,
            MIN_HYBRID_DENSE_SIMILARITY,
            filters.include_non_content,
            intent,
        )
    }

    /// Hybrid search with an explicit no-keyword dense floor. The public
    /// `search_hybrid` keeps the conservative release floor.
    pub fn search_hybrid_with_floor(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        model: &str,
        query_vector: Option<&[f32]>,
        dense_floor: f32,
    ) -> Result<Vec<SearchHit>> {
        if filters.is_empty_book_set() || limit == 0 {
            return Ok(Vec::new());
        }
        let candidates = hybrid_candidate_count(limit);
        let mut keyword = self.search_with_mode(query, filters, candidates, false)?;
        let keyword_empty = keyword.is_empty();
        let Some(query_vector) = query_vector else {
            keyword.truncate(limit);
            return Ok(keyword);
        };

        let intent = crate::query_fields::query_intent(query, filters.kind.as_deref());
        let keep_non_content =
            filters.include_non_content || crate::ranking::is_reference_query(query);
        let semantic = self.search_semantic_with_role_filter(
            model,
            filters,
            query_vector,
            candidates,
            keep_non_content,
        )?;
        fuse_hybrid_results_with_intent(
            query,
            keyword,
            keyword_empty,
            semantic,
            limit,
            dense_floor,
            filters.include_non_content,
            intent,
        )
    }

    pub fn chunk(&self, chunk_id: &str) -> Result<Option<Chunk>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                        printed_pages, exercise_label, solution_unit_id, pipeline_version, {}
                 FROM chunks WHERE chunk_id = ?1",
                    self.chunk_block_ids_column()
                ),
                params![chunk_id],
                |row| {
                    Ok(Chunk {
                        chunk_id: row.get(0)?,
                        chapter: row.get(1)?,
                        section: row.get(2)?,
                        pages: row.get(3)?,
                        kind: row.get(4)?,
                        tokens: row.get::<_, i64>(5)? as u32,
                        text: row.get(6)?,
                        text_hash: row.get(7)?,
                        printed_pages: row.get(8)?,
                        exercise_label: row.get(9)?,
                        solution_unit_id: row.get(10)?,
                        pipeline_version: row.get(11)?,
                        block_ids: json_column(row, 12)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn find_unit_by_exercise_label(
        &self,
        book_id: i64,
        label: &str,
        kind: Option<&str>,
    ) -> Result<Option<Chunk>> {
        let matches = self.chunks_by_query(
            &format!(
                "SELECT chunk_id, chapter, section, pages, kind, tokens, text, text_hash,
                    printed_pages, exercise_label, solution_unit_id, pipeline_version, {}
             FROM chunks
             WHERE book_id = ?1 AND exercise_label = ?2 AND (?3 IS NULL OR kind = ?3)
             ORDER BY id LIMIT 2",
                self.chunk_block_ids_column()
            ),
            params![book_id, label, kind],
        )?;
        if matches.len() > 1 && kind.is_some() {
            if kind == Some("solution") {
                // Still return the exercise, without guessing its answer.
                return Ok(None);
            }
            return Err(CoreError::msg(format!(
                "ambiguous exercise label {label}; request a unit by id (matches include {} and {})",
                matches[0].chunk_id, matches[1].chunk_id
            )));
        }
        Ok(matches.into_iter().next())
    }

    pub(super) fn chunks_by_query(
        &self,
        sql: &str,
        parameters: impl rusqlite::Params,
    ) -> Result<Vec<Chunk>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(parameters, chunk_from_row)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn chunk_book_id(&self, chunk_id: &str) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT book_id FROM chunks WHERE chunk_id = ?1",
                params![chunk_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?)
    }

    pub fn find_figure(&self, figure_id: &str) -> Result<Option<(FigureRow, String)>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    r#"SELECT f.figure_id, f.page, f.path, f.width, f.height, f.caption,
                          f.ai_draft, f.reviewed, f.ai_generated, b.slug, {}
                    FROM figures f JOIN books b ON b.id = f.book_id
                    WHERE f.figure_id = ?1"#,
                    self.figure_provenance_column()
                ),
                params![figure_id],
                |row| {
                    Ok((
                        FigureRow {
                            figure_id: row.get(0)?,
                            page: row.get::<_, i64>(1)? as u32,
                            path: row.get(2)?,
                            width: row.get::<_, i64>(3)? as u32,
                            height: row.get::<_, i64>(4)? as u32,
                            caption: row.get(5)?,
                            ai_draft: row.get(6)?,
                            revisions: Vec::new(),
                            reviewed: row.get::<_, i64>(7)? != 0,
                            ai_generated: row.get::<_, i64>(8)? != 0,
                            provenance: json_column(row, 10)?,
                        },
                        row.get::<_, String>(9)?,
                    ))
                },
            )
            .optional()?)
    }

    /// Rebuild the keyword index from the `chunks` table (and trigram/media indexes).
    pub fn rebuild_fts(&self) -> Result<usize> {
        if !self.fts {
            return Ok(0);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM chunks_fts", [])?;
        tx.execute(
            r#"INSERT INTO chunks_fts
                   (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
               SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                      b.tags, c.exercise_label
               FROM chunks c JOIN books b ON b.id = c.book_id"#,
            [],
        )?;
        if self.trigram_fts {
            tx.execute("DELETE FROM chunks_trigram_fts", [])?;
            tx.execute(
                r#"INSERT INTO chunks_trigram_fts
                       (chunk_id, title, subject, chapter, section, text, tags, exercise_label)
                   SELECT c.chunk_id, b.title, b.subject, c.chapter, c.section, c.text,
                          b.tags, c.exercise_label
                   FROM chunks c JOIN books b ON b.id = c.book_id"#,
                [],
            )?;
        }
        if self.media_fts {
            let book_ids: Vec<i64> = {
                let mut stmt = tx.prepare("SELECT id FROM books")?;
                let rows = stmt.query_map([], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            for book_id in book_ids {
                let descriptions = self.existing_media_descriptions(book_id)?;
                self.sync_media_fts_in_tx(&tx, book_id, &descriptions)?;
            }
        }
        tx.commit()?;
        self.stats().map(|stats| stats.chunks)
    }

    // --------------------------------------------------------------- search

    pub fn search(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        self.search_with_mode(query, filters, limit, true)
    }

    /// Shared keyword path. Direct keyword search expands natural-language
    /// questions with an OR pool; hybrid's keyword branch keeps strict
    /// complete-term retrieval so broad OR noise cannot displace dense
    /// candidates in reciprocal-rank fusion.
    fn search_with_mode(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        expand_natural_or: bool,
    ) -> Result<Vec<SearchHit>> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }

        if self.fts {
            // Keep a wider exact-match pool so a title-matching section opener
            // is not cut off by BM25 before the title prior is applied.
            let pool_limit = limit.saturating_mul(10).max(limit + 120);
            let mut hits = self.search_fts(query, filters, limit, pool_limit, expand_natural_or)?;
            if !filters.include_non_content && !crate::ranking::is_reference_query(query) {
                hits.retain(|hit| !hit.role.is_non_content());
            }
            crate::ranking::apply_keyword_title_prior_for_intent(
                query,
                &mut hits,
                crate::query_fields::query_intent(query, filters.kind.as_deref()),
            );
            hits.truncate(limit);
            Ok(hits)
        } else {
            let mut hits =
                self.search_like(query, filters, limit.saturating_mul(4).max(limit + 40))?;
            if !filters.include_non_content && !crate::ranking::is_reference_query(query) {
                hits.retain(|hit| !hit.role.is_non_content());
            }
            hits.truncate(limit);
            Ok(hits)
        }
    }

    /// List chunks for active filters without a query string.
    ///
    /// Filter chips in the UI are useful on their own ("show all exercises in
    /// this book"), not only as a narrowing step after typing a keyword.
    pub fn browse_chunks(&self, filters: &SearchFilters, limit: usize) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let role_col = self.chunk_role_column();
        let source_col = self.source_column();
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   substr(c.text, 1, 220) AS snip,
                    0.0 AS score,
                    {role_col} AS role,
                    {source_col} AS source_file
            FROM chunks c
            JOIN books b ON b.id = c.book_id
            WHERE (?1 IS NULL OR c.book_id = ?1)
              AND (?2 IS NULL OR c.kind = ?2)
              AND (?4 IS NULL OR c.book_id IN (SELECT value FROM json_each(?4)))
            ORDER BY b.title COLLATE NOCASE, c.book_id, c.id
            LIMIT ?3
            "#,
        ))?;

        let rows = stmt.query_map(
            params![
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Search figure captions and approved media descriptions via `media_fts`.
    /// Requires all query terms first, then tries German orthographic variants
    /// (`ß` ↔ `ss`, `ae/oe/ue` ↔ umlauts), relaxes to OR only when no caption
    /// matches every term, and finally falls back to inflection stems.
    pub fn search_media(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<MediaHit>> {
        if !self.media_fts || limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let terms = query_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        let all_terms = fts_terms_query(&terms, " AND ");
        let mut hits = self.query_media_fts(&all_terms, &terms, filters, limit)?;
        if hits.len() < limit
            && let Some(orthographic) = orthographic_fts_query(&terms, " AND ")
        {
            self.append_media_hits(&mut hits, &orthographic, &terms, filters, limit)?;
        }
        if hits.is_empty() && terms.len() > 1 {
            let any_terms = fts_terms_query(&terms, " OR ");
            hits = self.query_media_fts(&any_terms, &terms, filters, limit)?;
        }
        if hits.len() < limit
            && let Some(stemmed) = stemmed_fts_query(&terms, " AND ")
        {
            self.append_media_hits(&mut hits, &stemmed, &terms, filters, limit)?;
        }
        Ok(hits)
    }

    fn append_media_hits(
        &self,
        hits: &mut Vec<MediaHit>,
        match_query: &str,
        terms: &[String],
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<()> {
        let seen: std::collections::HashSet<String> =
            hits.iter().map(|hit| hit.media_id.clone()).collect();
        for hit in self.query_media_fts(match_query, terms, filters, limit)? {
            if !seen.contains(&hit.media_id) {
                hits.push(hit);
                if hits.len() == limit {
                    break;
                }
            }
        }
        Ok(())
    }

    fn query_media_fts(
        &self,
        match_query: &str,
        terms: &[String],
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<MediaHit>> {
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT media_fts.media_id, media_fts.book_id, b.slug, b.title,
                   media_fts.kind, media_fts.position, media_fts.caption, media_fts.description,
                   snippet(media_fts, 6, '«', '»', ' … ', 20) AS cap_snip,
                   snippet(media_fts, 7, '«', '»', ' … ', 20) AS desc_snip,
                   bm25(media_fts, 0.0, 0.0, 0.0, 0.0, 2.0, 1.5, 3.0, 3.0) AS score,
                   {} AS source_file,
                   COALESCE(f.caption, '') AS raw_caption,
                   COALESCE(f.provenance, '{{}}') AS provenance
            FROM media_fts
            JOIN books b ON b.id = media_fts.book_id
            LEFT JOIN figures f ON f.book_id = media_fts.book_id
                 AND f.figure_id = media_fts.media_id
            WHERE media_fts MATCH ?1
              AND (?2 IS NULL OR media_fts.book_id = ?2)
              AND (?4 IS NULL OR media_fts.book_id IN (SELECT value FROM json_each(?4)))
            ORDER BY score
            LIMIT ?3
            "#,
            self.source_column(),
        ))?;
        let rows = stmt.query_map(
            params![
                match_query,
                filters.book_id,
                limit as i64,
                filters.book_ids_json()?
            ],
            |row| {
                let source_file: String = row.get(11)?;
                let format = source_format_from_row(&source_file, 11)?;
                let position = row.get::<_, i64>(5)?.max(0) as u32;
                let fts_caption: String = row.get(6)?;
                let description: String = row.get(7)?;
                let cap_snip: String = row.get(8)?;
                let desc_snip: String = row.get(9)?;
                let raw_caption: String = row.get(12)?;
                let provenance: String = row.get(13)?;
                let extracted_labels =
                    serde_json::from_str::<crate::media::SourceProvenance>(&provenance)
                        .map(|value| value.extracted_labels)
                        .unwrap_or_default();
                let caption = if !raw_caption.trim().is_empty() {
                    raw_caption
                } else if extracted_labels.is_empty() {
                    fts_caption
                } else {
                    String::new()
                };
                let snippet = if !desc_snip.trim().is_empty() && !description.is_empty() {
                    desc_snip
                } else {
                    cap_snip
                };
                let match_source = if extracted_labels
                    .iter()
                    .any(|label| text_matches_terms(label, terms))
                {
                    "figure_label"
                } else if !description.trim().is_empty() && text_matches_terms(&description, terms)
                {
                    "media_description"
                } else if row.get::<_, String>(4)?.as_str() == "figure" {
                    "figure_caption"
                } else {
                    "media_description"
                };
                Ok(MediaHit {
                    media_id: row.get(0)?,
                    book_id: row.get(1)?,
                    book_slug: row.get(2)?,
                    book_title: row.get(3)?,
                    kind: row.get(4)?,
                    position,
                    caption: (!caption.is_empty()).then_some(caption),
                    description: (!description.is_empty()).then_some(description),
                    match_source: match_source.to_string(),
                    extracted_labels,
                    snippet,
                    score: row.get(10)?,
                    source_file,
                    source_location: format.location(&position.to_string(), None),
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn search_fts(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
        pool_limit: usize,
        expand_natural_or: bool,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let terms = query_terms(query);
        if terms.is_empty() {
            return Ok(Vec::new());
        }

        // Require every content word first: a query like "Welthandel Zölle"
        // should not rank a passage that only mentions one of them above a
        // passage that answers both.
        let all_terms = fts_terms_query(&terms, " AND ");
        let mut hits = self.query_fts_table("chunks_fts", &all_terms, filters, limit)?;
        // Conservative spelling variants (`ß`/`ss`, `ae`/`oe`/`ue` umlauts)
        // still satisfy every term, so try them before relaxing to any-term
        // matching: a partial match must not fill the page ahead of a complete
        // one (e.g. "Strasse Brücke" with limit 1).
        if hits.len() < limit
            && let Some(orthographic) = orthographic_fts_query(&terms, " AND ")
        {
            self.append_fts_hits(&mut hits, "chunks_fts", &orthographic, filters, limit)?;
        }
        // Complete-match alternatives for ALL-CAPS acronyms (DDR -> Deutsche
        // Demokratische Republik) and long closed compounds (Mauerbau ->
        // Mauer + Bau). These are tried before any-term relaxation so a
        // genuine full match still outranks partial noise.
        if hits.len() < limit
            && let Some(expanded) = alias_expanded_fts_query(&terms)
        {
            self.append_fts_hits(&mut hits, "chunks_fts", &expanded, filters, limit)?;
        }
        // If nothing contains every term (even after spelling expansion),
        // relax to OR so partial recall never turns into an empty result page.
        if hits.is_empty() && terms.len() > 1 {
            let any_terms = fts_terms_query(&terms, " OR ");
            hits = self.query_fts_table("chunks_fts", &any_terms, filters, limit)?;
        }
        // Broader inflection stems are weaker evidence; they only fill room
        // left after exact, orthographic and any-term matches.
        if hits.len() < limit
            && let Some(stemmed) = stemmed_fts_query(&terms, " AND ")
        {
            self.append_fts_hits(&mut hits, "chunks_fts", &stemmed, filters, limit)?;
        }
        // A trigram cannot represent a one-digit label. Once a numbered
        // match exists, don't add unrelated units by dropping the number.
        if self.trigram_fts
            && hits.len() < limit
            && (hits.is_empty() || !terms.iter().any(|t| t.len() == 1))
        {
            let trigram_terms: Vec<String> = terms
                .iter()
                .filter(|term| term.chars().count() >= 3)
                .cloned()
                .collect();
            if !trigram_terms.is_empty() {
                // Trigram matching handles umlaut/ligature and compound
                // spelling differences. Keep it strict when the prefix index
                // already found something, and fall back to OR only when the
                // whole query is otherwise empty.
                let joiner = if hits.is_empty() { " OR " } else { " AND " };
                let trigram_query = trigram_terms_query(&trigram_terms, joiner);
                self.append_fts_hits(
                    &mut hits,
                    "chunks_trigram_fts",
                    &trigram_query,
                    filters,
                    limit,
                )?;
            }
        }
        if pool_limit > limit {
            let seen: std::collections::HashSet<String> =
                hits.iter().map(|hit| hit.chunk_id.clone()).collect();
            for hit in self.query_fts_table("chunks_fts", &all_terms, filters, pool_limit)? {
                if !seen.contains(&hit.chunk_id) {
                    hits.push(hit);
                }
            }
        }
        // Natural-language questions often carry extra modifiers or ask with
        // verbs that do not occur in the source ("Wie kam es zum Bau der
        // Berliner Mauer?"). In direct keyword search, pool an OR pass so
        // title/rare-term candidates can compete instead of being hidden by
        // one missing modifier. Short keyword queries and hybrid's keyword
        // branch stay strict.
        if expand_natural_or && is_natural_language_query(query) && terms.len() > 1 {
            let any_terms = fts_terms_query(&terms, " OR ");
            let or_cap = hits.len().saturating_add(64);
            self.append_fts_hits(&mut hits, "chunks_fts", &any_terms, filters, or_cap)?;
        }
        Ok(hits)
    }

    /// Append hits whose chunk_id is not already present, stopping at `limit`.
    fn append_fts_hits(
        &self,
        hits: &mut Vec<SearchHit>,
        table: &str,
        match_query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<()> {
        let seen: std::collections::HashSet<String> =
            hits.iter().map(|hit| hit.chunk_id.clone()).collect();
        for hit in self.query_fts_table(table, match_query, filters, limit)? {
            if !seen.contains(&hit.chunk_id) {
                hits.push(hit);
                if hits.len() == limit {
                    break;
                }
            }
        }
        Ok(())
    }

    fn query_fts_table(
        &self,
        table: &str,
        match_query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let role_col = self.chunk_role_column();
        let source_col = self.source_column();
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   snippet({table}, 5, '«', '»', ' … ', 22) AS snip,
                    bm25({table}, 0.0, 4.0, 2.0, 2.5, 2.5, 1.0, 2.0, 2.0) AS score,
                    {role_col} AS role,
                    {source_col} AS source_file
            FROM {table}
            JOIN chunks c ON c.chunk_id = {table}.chunk_id
            JOIN books b ON b.id = c.book_id
            WHERE {table} MATCH ?1
              AND (?2 IS NULL OR c.book_id = ?2)
              AND (?3 IS NULL OR c.kind = ?3)
              AND (?5 IS NULL OR c.book_id IN (SELECT value FROM json_each(?5)))
            ORDER BY score
            LIMIT ?4
            "#,
        ))?;

        let rows = stmt.query_map(
            params![
                match_query,
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    fn search_like(
        &self,
        query: &str,
        filters: &SearchFilters,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        if limit == 0 || filters.is_empty_book_set() {
            return Ok(Vec::new());
        }
        let pattern = format!("%{}%", query.to_lowercase());
        let role_col = self.chunk_role_column();
        let source_col = self.source_column();
        let mut stmt = self.conn.prepare(&format!(
            r#"
            SELECT c.chunk_id, c.book_id, b.slug, b.title, c.chapter, c.section,
                   c.pages, c.kind, c.printed_pages, c.exercise_label, c.text,
                   substr(c.text, 1, 220) AS snip,
                    0.0 AS score,
                    {role_col} AS role,
                    {source_col} AS source_file
            FROM chunks c
            JOIN books b ON b.id = c.book_id
            WHERE lower(c.text) LIKE ?1
              AND (?2 IS NULL OR c.book_id = ?2)
              AND (?3 IS NULL OR c.kind = ?3)
              AND (?5 IS NULL OR c.book_id IN (SELECT value FROM json_each(?5)))
            LIMIT ?4
            "#,
        ))?;

        let rows = stmt.query_map(
            params![
                pattern,
                filters.book_id,
                filters.kind,
                limit as i64,
                filters.book_ids_json()?
            ],
            search_hit_from_row,
        )?;

        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

/// Case- and orthography-insensitive form for match-source classification:
/// folds `ä/ö/ü/ß` and their ASCII keyboard spellings `ae/oe/ue/ss` together.
fn fold_orthography(text: &str) -> String {
    let mut folded = String::with_capacity(text.len());
    let lower = text.to_lowercase();
    let mut chars = lower.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            'ä' | 'ö' | 'ü' => folded.push(match ch {
                'ä' => 'a',
                'ö' => 'o',
                _ => 'u',
            }),
            'ß' => folded.push_str("ss"),
            'a' if chars.peek() == Some(&'e') => {
                chars.next();
                folded.push('a');
            }
            'o' if chars.peek() == Some(&'e') => {
                chars.next();
                folded.push('o');
            }
            'u' if chars.peek() == Some(&'e') => {
                chars.next();
                folded.push('u');
            }
            other => folded.push(other),
        }
    }
    folded
}

fn text_matches_terms(text: &str, terms: &[String]) -> bool {
    let lower = text.to_lowercase();
    let folded = fold_orthography(text);
    terms.iter().any(|term| {
        !term.is_empty()
            && (lower.contains(&term.to_lowercase()) || folded.contains(&fold_orthography(term)))
    })
}
