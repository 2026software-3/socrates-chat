//! Catalog and verified external retrieval. Student vectors exist only for the current request.
mod external;
use super::selection::Proposal;
use super::{Candidate, content, store::Source, trace};
use crate::{
    AppState,
    ai::{
        ChatRole, ChatTurn,
        embeddings::{DIMENSIONS, Embeddings},
        pii::mask,
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use std::{collections::HashMap, time::Duration};
use uuid::Uuid;

const BATCH: usize = 32;
const NEIGHBORS: usize = 10;
const TEACHER_EXTRAS: usize = 5;
// A conservative byte bound per embedding input, separate from the final LLM input.
const INPUT_BYTES: usize = 7500;

fn document(c: &Candidate) -> String {
    let e = &c.editions[0];
    let mut text = format!(
        "{}\n{}\n{}\n{}",
        e.title,
        e.authors.as_deref().unwrap_or_default(),
        e.teacher_note.as_deref().unwrap_or_default(),
        e.description.as_deref().unwrap_or_default()
    );
    for page in &c.web_content {
        text.push('\n');
        text.push_str(&page.snippet);
    }
    mask(text)
}

fn queries(source: &Source, turns: &[ChatTurn]) -> Vec<String> {
    let mut dialogue = String::new();
    for t in turns {
        dialogue.push_str(match t.role {
            ChatRole::User => "\nstudent: ",
            ChatRole::Assistant => "\nassistant: ",
        });
        dialogue.push_str(&t.content);
    }
    let mut result = vec![mask(format!("{}{}", source.title, dialogue))];
    let parts: Vec<_> = [&source.stance, &source.reasons, &source.claim]
        .into_iter()
        .filter_map(|s| s.as_deref())
        .filter(|s| !s.trim().is_empty())
        .collect();
    if !parts.is_empty() {
        result.push(mask(parts.join("\n")));
    }
    result
}

// Split long UTF-8 inputs, then take a length-weighted normalized mean per document.
async fn request(
    pool: &PgPool,
    client: &Embeddings,
    inputs: &[String],
    kind: &str,
    stats: &mut IndexStats,
) -> Result<Vec<Vec<f32>>, ()> {
    let mut chunks = Vec::new();
    let mut owners = Vec::new();
    for (i, text) in inputs.iter().enumerate() {
        let mut remaining = text.as_str();
        while !remaining.is_empty() {
            let (part, rest) = remaining.split_at(remaining.floor_char_boundary(INPUT_BYTES));
            if !part.trim().is_empty() {
                chunks.push(part.to_owned());
                owners.push(i);
            }
            remaining = rest;
        }
    }
    let mut output = vec![vec![0.0; DIMENSIONS]; inputs.len()];
    for (batch, indices) in chunks.chunks(BATCH).zip(owners.chunks(BATCH)) {
        let (vectors, tokens) = client.embed(pool, batch).await?;
        stats.calls += 1;
        stats.tokens += tokens;
        stats.request_tokens.push(tokens);
        trace::record(
            "embedding_usage",
            json!({"kind":kind,"count":batch.len(),"tokens":tokens,"model":client.model}),
        );
        tracing::info!(kind, inputs = batch.len(), tokens, "book embedding usage");
        for ((v, part), &i) in vectors.into_iter().zip(batch).zip(indices) {
            let weight = part.chars().count() as f32;
            for (dest, x) in output[i].iter_mut().zip(v) {
                *dest += weight * x;
            }
        }
    }
    for vector in &mut output {
        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !norm.is_finite() || norm == 0.0 {
            return Err(());
        }
        for x in vector {
            *x /= norm;
        }
    }
    Ok(output)
}

#[derive(Default)]
pub struct IndexStats {
    pub indexed: usize,
    pub tokens: u64,
    pub calls: usize,
    pub request_tokens: Vec<u64>,
}
async fn vectors(
    pool: &PgPool,
    client: &Embeddings,
    candidates: &[Candidate],
    stats: &mut IndexStats,
) -> Result<Vec<Vec<f32>>, ()> {
    let ids = candidates
        .iter()
        .map(|c| c.editions[0].book_id.ok_or(()))
        .collect::<Result<Vec<_>, _>>()?;
    let cached=sqlx::query_as::<_,(Uuid,Vec<u8>,Vec<f32>)>(
        "SELECT book_id,content_hash,embedding FROM book_embeddings WHERE model=$1 AND book_id=ANY($2)")
        .bind(&client.model).bind(&ids).fetch_all(pool).await.map_err(|_|())?;
    let mut cached: HashMap<_, _> = cached.into_iter().map(|(id, h, v)| (id, (h, v))).collect();
    let mut result = vec![Vec::new(); ids.len()];
    let mut missing = Vec::new();
    for (i, c) in candidates.iter().enumerate() {
        let text = document(c);
        let hash = Sha256::digest(text.as_bytes()).to_vec();
        if let Some((previous, v)) = cached.remove(&ids[i])
            && previous == hash
            && v.len() == DIMENSIONS
            && v.iter().all(|x| x.is_finite())
        {
            result[i] = v;
        } else {
            missing.push((i, hash, text));
        }
    }
    for batch in missing.chunks(BATCH) {
        let input = batch.iter().map(|x| x.2.clone()).collect::<Vec<_>>();
        let new = request(pool, client, &input, "catalog", stats).await?;
        stats.indexed += batch.len();

        let mut tx = pool.begin().await.map_err(|_| ())?;
        for ((i, hash, _), v) in batch.iter().zip(new) {
            sqlx::query("INSERT INTO book_embeddings(book_id,model,content_hash,embedding) VALUES($1,$2,$3,$4)
                ON CONFLICT(book_id,model) DO UPDATE SET content_hash=EXCLUDED.content_hash,embedding=EXCLUDED.embedding,indexed_at=clock_timestamp()
                WHERE book_embeddings.content_hash<>EXCLUDED.content_hash")
                .bind(ids[*i]).bind(&client.model).bind(hash).bind(&v).execute(&mut *tx).await.map_err(|_|())?;
            result[*i] = v;
        }
        tx.commit().await.map_err(|_| ())?;
    }
    Ok(result)
}

// Read after commit. Serialize refreshes so a fast second edit cannot be
// overwritten by the slower response from the first edit.
pub(in crate::books) fn schedule(state: &AppState, work_id: Uuid) {
    if let Some(digests) = state.config.book_digests.clone() {
        let pool = state.pool.clone();
        tokio::spawn(async move {
            static DIGEST_QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
            let _guard = DIGEST_QUEUE.lock().await;
            if digests.index(&pool, Some(work_id)).await.is_err() {
                tracing::warn!(
                    "book digest refresh failed, original descriptions remain available"
                );
            }
        });
    }
    let Some(client) = state.config.book_embeddings.clone() else {
        return;
    };
    let pool = state.pool.clone();
    tokio::spawn(async move {
        static QUEUE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = QUEUE.lock().await;
        if refresh(&pool, &client, work_id).await.is_err() {
            tracing::warn!("book embedding refresh failed, will retry on retrieval");
        }
    });
}

async fn refresh(pool: &PgPool, client: &Embeddings, work_id: Uuid) -> Result<(), ()> {
    let Some(work) = crate::books::store::get_work(pool, work_id)
        .await
        .map_err(|_| ())?
    else {
        return Ok(());
    };
    for language in ["en", "zh-TW", "es"] {
        if let Some(mut candidate) = Candidate::from_work(work.clone(), false, language)
            && !candidate.priority(language).0
        {
            let group = std::slice::from_mut(&mut candidate);
            content::load(pool, language, group).await;
            vectors(pool, client, group, &mut IndexStats::default()).await?;
        }
    }
    Ok(())
}

/// Warm the same catalog candidates as the recommendation path, with no dialogue data.
pub async fn index_catalog(pool: &PgPool, client: &Embeddings) -> Result<IndexStats, &'static str> {
    let mut stats = IndexStats::default();
    for language in ["en", "zh-TW", "es"] {
        let works = super::store::shared(pool, &[], language)
            .await
            .map_err(|_| "catalog unavailable")?;
        let mut candidates: Vec<_> = works
            .into_iter()
            .filter_map(|w| Candidate::from_work(w, false, language))
            .filter(|c| !c.priority(language).0)
            .collect();
        content::load(pool, language, &mut candidates).await;
        vectors(pool, client, &candidates, &mut stats)
            .await
            .map_err(|_| "catalog indexing failed")?;
        external::documents(pool, client, language, None, usize::MAX, &mut stats)
            .await
            .map_err(|_| "external indexing failed")?;
    }
    Ok(stats)
}

pub(super) fn shortlist(candidates: &[Candidate], scores: &[f32], language: &str) -> Vec<usize> {
    let mut order = (0..candidates.len()).collect::<Vec<_>>();
    order.sort_by(|&a, &b| {
        candidates[a]
            .priority(language)
            .0
            .cmp(&candidates[b].priority(language).0)
            .then_with(|| scores[b].total_cmp(&scores[a]))
    });
    let mut ids = order.iter().take(NEIGHBORS).copied().collect::<Vec<_>>();
    ids.extend(
        order
            .iter()
            .skip(NEIGHBORS)
            .copied()
            .filter(|&i| candidates[i].teacher_recommended)
            .take(TEACHER_EXTRAS),
    );
    ids
}

async fn retrieve(
    state: &AppState,
    client: &Embeddings,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &mut [Candidate],
) -> Result<(Vec<usize>, Vec<Vec<f32>>, f32), ()> {
    content::load(&state.pool, &source.language, candidates).await;
    let docs = vectors(&state.pool, client, candidates, &mut IndexStats::default()).await?;
    let q = request(
        &state.pool,
        client,
        &queries(source, turns),
        "discussion",
        &mut IndexStats::default(),
    )
    .await?;
    let scores = docs
        .iter()
        .map(|d| {
            q.iter()
                .map(|v| v.iter().zip(d).map(|(a, b)| a * b).sum::<f32>())
                .fold(f32::NEG_INFINITY, f32::max)
        })
        .collect::<Vec<_>>();
    let ids = shortlist(candidates, &scores, &source.language);
    let threshold = external::reference_score(&ids, &docs, &q);
    Ok((ids, q, threshold))
}

pub(super) async fn filter(
    state: &AppState,
    source: &Source,
    turns: &[ChatTurn],
    candidates: &mut Vec<Candidate>,
) -> Vec<Proposal> {
    let Some(client) = &state.config.book_embeddings else {
        return Vec::new();
    };
    let catalog = async {
        if candidates.len() <= NEIGHBORS {
            return None;
        }
        match tokio::time::timeout(
            Duration::from_secs(30),
            retrieve(state, client, source, turns, candidates),
        )
        .await
        {
            Ok(Ok((ids, q, threshold))) => {
                trace::record(
                    "embedding_selection",
                    json!({"available":candidates.len(),"selected":ids.len()}),
                );
                *candidates = ids.into_iter().map(|i| candidates[i].clone()).collect();
                Some((q, threshold))
            }
            _ => {
                tracing::warn!("embedding retrieval unavailable, using catalog order");
                None
            }
        }
    };
    // Overlap public vector preparation with the catalog. An unavailable
    // secondary source must never discard the catalog shortlist.
    let public = async {
        // Keep assistant hypotheses out of the lexical gate. Both speakers
        // still inform semantic retrieval and selection.
        let mut terms = external::terms(&source.title);
        for turn in turns
            .iter()
            .filter(|turn| matches!(turn.role, ChatRole::User))
        {
            terms.extend(external::terms(&turn.content));
        }
        if terms.is_empty() {
            return Ok(Vec::new());
        }
        external::documents(
            &state.pool,
            client,
            &source.language,
            Some(&terms),
            4,
            &mut IndexStats::default(),
        )
        .await
    };
    let (discussion, docs) = tokio::join!(
        catalog,
        tokio::time::timeout(Duration::from_secs(5), public)
    );
    let Ok(Ok(docs)) = docs else {
        trace::record("external_embedding_unavailable", json!({}));
        return Vec::new();
    };
    if docs.is_empty() {
        return Vec::new();
    }
    let (q, threshold) = match discussion {
        Some(pair) => pair,
        None if candidates.len() <= NEIGHBORS => {
            let mut stats = IndexStats::default();
            let inputs = queries(source, turns);
            let request = request(&state.pool, client, &inputs, "discussion", &mut stats);
            let Ok(Ok(q)) = tokio::time::timeout(Duration::from_secs(5), request).await else {
                return Vec::new();
            };
            (q, 0.)
        }
        None => return Vec::new(),
    };
    let hints = external::rank(docs, &q, threshold);
    trace::record("external_embedding_rank", json!({"eligible":hints.len()}));
    hints
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Json, Router, routing::post};
    use serde_json::Value;
    use std::sync::{Arc, Mutex};

    #[sqlx::test]
    async fn unfiltered_catalog_includes_every_eligible_work(pool: PgPool) {
        sqlx::query("INSERT INTO books(title,language) SELECT 'Test ' || i,'en' FROM generate_series(1,45) i")
            .execute(&pool).await.unwrap();
        assert_eq!(
            super::super::store::shared(&pool, &[], "en")
                .await
                .unwrap()
                .len(),
            45
        );
    }

    #[sqlx::test]
    async fn catalog_reuses_vectors_and_reindexes_changed_teacher_notes(pool: PgPool) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = calls.clone();
        let app = Router::new().route(
            "/",
            post(move |Json(payload): Json<Value>| {
                let input = payload["input"].as_array().unwrap();
                observed.lock().unwrap().push(input.clone());
                let rows = input
                    .iter()
                    .enumerate()
                    .rev()
                    .map(|(index, _)| json!({"index":index,"embedding":vec![1.0;DIMENSIONS]}))
                    .collect::<Vec<_>>();
                async move {
                    Json(json!({"model":"synthetic-model","data":rows,"usage":{"total_tokens":7}}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Embeddings::synthetic(format!("http://{}/", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let id:Uuid=sqlx::query_scalar("INSERT INTO books(title,authors,language,description,recommendation_note) VALUES('Example','Author','en',$1,'First note') RETURNING id")
            .bind(format!("{}End marker","段".repeat(3000))).fetch_one(&pool).await.unwrap();
        let work_id: Uuid = sqlx::query_scalar("SELECT work_id FROM books WHERE id=$1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        // No system key yet. Never send a catalog request using a private fallback.
        assert!(refresh(&pool, &client, work_id).await.is_err());
        assert!(calls.lock().unwrap().is_empty());
        crate::ai::book_openai::BookOpenAi::seed(&pool).await;
        refresh(&pool, &client, work_id).await.unwrap();
        assert_eq!(index_catalog(&pool, &client).await.unwrap().calls, 0);
        sqlx::query("UPDATE books SET recommendation_note='New note' WHERE id=$1")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        refresh(&pool, &client, work_id).await.unwrap();
        assert_eq!(index_catalog(&pool, &client).await.unwrap().indexed, 0);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM book_embeddings")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let events = calls.lock().unwrap();
        assert_eq!(events.len(), 2);
        assert!(events[0][0].as_str().unwrap().contains("First note"));
        assert!(events[0][1].as_str().unwrap().contains("End marker"));
        assert!(events[1][0].as_str().unwrap().contains("New note"));
        server.abort();
    }
}
