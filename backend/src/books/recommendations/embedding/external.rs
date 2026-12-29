//! Retrieve public verified editions only. Recheck identity before use.
use super::*;
use crate::books::recommendations::selection::Proposal;
use sqlx::types::Json;
use std::collections::HashSet;

// Apply only to unsolicited hints. Direct nominations and confirmed aliases
// still work across languages even when there is no literal overlap.
pub(super) fn terms(text: &str) -> HashSet<String> {
    let mut result = HashSet::new();
    let text = hanconv::t2s(text).to_lowercase();
    let han = |c: char| matches!(c, '\u{3400}'..='\u{9fff}');
    for run in text.split(|c| !han(c)) {
        let chars = run.chars().collect::<Vec<_>>();
        for part in chars.windows(3) {
            let gram: String = part.iter().collect();
            if !matches!(
                gram.as_str(),
                "我觉得"
                    | "为什么"
                    | "是不是"
                    | "我认为"
                    | "我们都"
                    | "的时候"
                    | "一个人"
                    | "什么是"
                    | "是什么"
            ) {
                result.insert(gram);
            }
        }
    }
    for word in text.split(|c: char| !c.is_alphabetic() || han(c)) {
        if word.chars().count() >= 5
            && !matches!(
                word,
                "about"
                    | "could"
                    | "their"
                    | "there"
                    | "these"
                    | "those"
                    | "would"
                    | "should"
                    | "which"
                    | "where"
                    | "think"
                    | "really"
                    | "cuando"
                    | "porque"
                    | "sobre"
                    | "todos"
                    | "puede"
                    | "tiene"
                    | "hacer"
                    | "entre"
                    | "otros"
                    | "personas"
            )
        {
            result.insert(word.to_owned());
        }
    }
    result
}

fn overlap(query: &HashSet<String>, title: &str, description: &str) -> bool {
    !query.is_disjoint(&terms(title)) || !query.is_disjoint(&terms(description))
}

#[derive(sqlx::FromRow)]
struct Row {
    title: String,
    author: String,
    description: String,
    #[sqlx(json(nullable))]
    vector: Option<Vec<f32>>,
}

// A verified edition is immutable. Its vector is derived only from public
// metadata, never a previous student's query, score or recommendation.
pub(super) async fn documents(
    pool: &PgPool,
    client: &Embeddings,
    language: &str,
    query: Option<&HashSet<String>>,
    limit: usize,
    stats: &mut IndexStats,
) -> Result<Vec<(Proposal, Vec<f32>)>, ()> {
    let rows = sqlx::query_as::<_, Row>(
        "SELECT DISTINCT ON (verified_title_key,verified_author_key)
         name->>'title' AS title,name->>'author' AS author,
         editions->0->'book'->>'description' AS description,
         CASE WHEN name->'retrieval'->>'model'=$2 THEN name->'retrieval'->'vector' END AS vector
         FROM external_book_knowledge WHERE language=$1 AND NOT conflicted
           AND length(trim(editions->0->'book'->>'description'))>0
         ORDER BY verified_title_key,verified_author_key,verified_at DESC,title_key,author_key",
    )
    .bind(language)
    .bind(&client.model)
    .fetch_all(pool)
    .await
    .map_err(|_| ())?;
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for row in rows {
        if query.is_some_and(|q| !overlap(q, &row.title, &row.description)) {
            continue;
        }
        let p = Proposal {
            title: row.title,
            author: row.author,
            ..Default::default()
        };
        if p.query().is_err() {
            continue;
        }
        if let Some(v) = row.vector
            && v.len() == DIMENSIONS
            && v.iter().all(|f| f.is_finite())
        {
            found.push((p, v));
        } else if missing.len() < limit
            && let Some(desc) = crate::books::description::plain(&row.description)
        {
            missing.push((p, row.description, desc));
        }
    }
    for batch in missing.chunks(BATCH) {
        let texts = batch
            .iter()
            .map(|(p, _, desc)| mask(format!("{}\n{}\n{}", p.title, p.author, desc)))
            .collect::<Vec<_>>();
        let embeddings = request(pool, client, &texts, "external", stats).await?;
        for ((p, description, _), v) in batch.iter().zip(embeddings) {
            let saved = sqlx::query(
                "UPDATE external_book_knowledge SET name=jsonb_set(name,'{retrieval}',$1)
                WHERE language=$2 AND NOT conflicted AND name->>'title'=$3 AND name->>'author'=$4
                AND editions->0->'book'->>'description'=$5",
            )
            .bind(Json(json!({"model":client.model,"vector":v})))
            .bind(language)
            .bind(&p.title)
            .bind(&p.author)
            .bind(description)
            .execute(pool)
            .await;
            if saved.is_err() {
                tracing::warn!("external embedding persistence unavailable");
            }
            stats.indexed += 1;
            found.push((p.clone(), v));
        }
    }
    Ok(found)
}

fn similarity(v: &[f32], queries: &[Vec<f32>]) -> f32 {
    queries
        .iter()
        .map(|q| q.iter().zip(v).map(|(x, y)| x * y).sum::<f32>())
        .sum::<f32>()
}

// Compare against the stronger half of this discussion's existing shortlist.
// A tiny knowledge base can otherwise contribute an unrelated top result.
pub(super) fn reference_score(ids: &[usize], docs: &[Vec<f32>], queries: &[Vec<f32>]) -> f32 {
    let mut scores = ids
        .iter()
        .take(NEIGHBORS)
        .map(|&i| similarity(&docs[i], queries))
        .collect::<Vec<_>>();
    scores.sort_by(|a, b| b.total_cmp(a));
    scores
        .get(scores.len().saturating_sub(1) / 2)
        .copied()
        .unwrap_or_default()
        .max(0.)
}

pub(super) fn rank(
    docs: Vec<(Proposal, Vec<f32>)>,
    queries: &[Vec<f32>],
    threshold: f32,
) -> Vec<Proposal> {
    let mut scored = docs
        .into_iter()
        .map(|(p, v)| (p, similarity(&v, queries)))
        .filter(|(_, s)| *s > threshold)
        .collect::<Vec<_>>();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.into_iter().take(3).map(|(p, _)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_hint_needs_more_than_a_generic_high_vector_score() {
        let student = terms("電車難題：多數人有權替少數人決定生死嗎");
        let docs = ["未來新世界", "電車難題與道德"]
            .into_iter()
            .filter(|title| overlap(&student, title, ""))
            .map(|title| {
                (
                    Proposal {
                        title: title.into(),
                        ..Default::default()
                    },
                    vec![1.0, 0.0],
                )
            })
            .collect();
        let hints = rank(docs, &[vec![1.0, 0.0]], 0.1);
        assert_eq!(hints.len(), 1);
        assert_eq!(hints[0].title, "電車難題與道德");
        assert!(overlap(&student, "選擇", "少数人的权利"));
        assert!(!overlap(
            &terms("Is that really their choice?"),
            "Their world",
            "that"
        ));
        assert!(overlap(
            &terms("¿Qué significa la justicia?"),
            "JUSTICIA",
            ""
        ));
    }

    #[test]
    fn retrieval_considers_the_students_explanation_as_well_as_the_topic() {
        let make = |t: &str| Proposal {
            title: t.into(),
            ..Default::default()
        };
        let docs = vec![
            (make("topic only"), vec![1., 0.]),
            (make("specific dilemma"), vec![0.6, 0.8]),
        ];
        let query = [vec![1., 0.], vec![0., 1.]];
        let threshold = reference_score(
            &[0, 1, 2],
            &[vec![0.6, 0.7], vec![0.6, 0.5], vec![0.4, 0.4]],
            &query,
        );
        let order = rank(docs, &query, threshold);
        assert_eq!(order.len(), 1);
        assert_eq!(order[0].title, "specific dilemma");
    }

    #[sqlx::test]
    async fn confirmed_public_description_is_embedded_once_and_conflicts_drop_out(pool: PgPool) {
        use axum::{Json, Router, routing::post};
        use serde_json::Value;
        crate::ai::book_openai::BookOpenAi::seed(&pool).await;
        let app=Router::new().route("/",post(|Json(payload):Json<Value>|async move{
            assert_eq!(payload["input"],json!(["Example\nTest Author\nPublic book text"]));
            Json(json!({"model":"synthetic-model","data":[{"index":0,"embedding":vec![1.0;DIMENSIONS]}],"usage":{"total_tokens":7}}))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Embeddings::synthetic(format!("http://{}/", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        sqlx::query("INSERT INTO external_book_knowledge(title_key,author_key,verified_title_key,verified_author_key,language,name,editions,identities)
            VALUES ('example','test author','example','test author','en',$1,$2,ARRAY['source:synthetic'])")
            .bind(sqlx::types::Json(json!({"title":"Example","author":"Test Author"})))
            .bind(sqlx::types::Json(json!([{"book":{"description":"<p>Public book text</p>"}}])))
            .execute(&pool).await.unwrap();
        let mut stats = IndexStats::default();
        for _ in 0..2 {
            let entries = documents(&pool, &client, "en", None, 4, &mut stats)
                .await
                .unwrap();
            assert_eq!(entries.len(), 1);
            assert_eq!(stats.calls, 1);
        }
        assert!(
            documents(&pool, &client, "es", None, 4, &mut stats)
                .await
                .unwrap()
                .is_empty()
        );
        sqlx::query("UPDATE external_book_knowledge SET conflicted=true")
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            documents(&pool, &client, "en", None, 4, &mut stats)
                .await
                .unwrap()
                .is_empty()
        );
        server.abort();
    }
}
