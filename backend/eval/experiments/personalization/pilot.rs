pub async fn pilot(state: &AppState) {
    use crate::ai::{ChatRole, ChatTurn};
    let route = state.system_route().await;
    println!("{} {}", RULES_VERSION, route.model);
    assert_eq!(route.model, "gpt-6-luna");
    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read("dialogue.json").unwrap()).unwrap();
    let id = Uuid::new_v4();
    let source = store::Source {
        id,
        user_id: Uuid::new_v4(),
        classroom_id: None,
        activity_id: None,
        topic_id: None,
        title: data["topic"].as_str().unwrap().to_owned(),
        guiding_questions: vec![],
        language: "zh-TW".into(),
        stance: Some(data["stance"].as_str().unwrap().into()),
        reasons: Some(data["reasons"].as_str().unwrap().into()),
        claim: Some(data["claim"].as_str().unwrap().into()),
        eligible: true,
    };
    let turns: Vec<_> = data["turns"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(i, v)| ChatTurn {
            role: if i % 2 == 0 {
                ChatRole::Assistant
            } else {
                ChatRole::User
            },
            content: v.as_str().unwrap().into(),
        })
        .collect();
    let job = async {
        assert!(trace::enabled());
        assert!(state.config.book_embeddings.is_some());
        let reference = store::references(&state.pool, source.activity_id, source.topic_id)
            .await
            .unwrap();
        let ids: Vec<_> = reference.iter().map(|work| work.id).collect();
        let mut candidates: Vec<_> = reference
            .iter()
            .cloned()
            .filter_map(|work| Candidate::from_work(work, true, &source.language))
            .collect();
        candidates.extend(
            store::shared(&state.pool, &ids, &source.language)
                .await
                .unwrap()
                .into_iter()
                .filter_map(|work| Candidate::from_work(work, false, &source.language)),
        );
        candidates.sort_by_key(|candidate| candidate.priority(&source.language));

        for candidate in &mut candidates {
            candidate.teacher_recommended = candidate
                .editions
                .iter()
                .any(|e| Some(e.title.as_str()) == data["teacher"].as_str());
        }
        trace::record(
            "sim_catalog",
            serde_json::json!({"before":candidates.len(),"teacher":candidates.iter().filter(|c|c.teacher_recommended).count()}),
        );
        candidates.sort_by_key(|c| (!c.teacher_recommended, c.priority(&source.language)));
        let result = async {
            let filter = trace::stage("embedding_filter");
            embedding::filter(state, &source, &turns, &mut candidates).await;
            drop(filter);
            std::fs::write(
                "candidates.json",
                serde_json::to_vec(
                    &candidates
                        .iter()
                        .map(|c| &c.editions[0].title)
                        .collect::<Vec<_>>(),
                )
                .unwrap(),
            )
            .unwrap();
            let routing = trace::stage("search_key_routing");
            let plan = super::search_keys::Plan::load(state, None, source.classroom_id).await;
            let mut scoped = state.clone();
            if scoped.book_web_search.is_none()
                && let Some((search, fallback)) =
                    plan.web_search(&scoped.config.book_search_fallback)
            {
                scoped.book_web_search = Some(search);
                scoped.book_web_fallback = fallback;
            }
            drop(routing);
            plan.run(super::sources::with_volume_cache(
                Some(&state.pool),
                selection::generate(&scoped, &source, &turns, &candidates),
            ))
            .await
        }
        .await;
        match result {
            Ok(books) => {
                trace::record(
                    "result",
                    serde_json::json!({"status":"ok","count":books.len()}),
                );
                std::fs::write("books.json", serde_json::to_vec_pretty(&books).unwrap()).unwrap();
                println!("books {}", books.len());
            }
            Err(e) => {
                trace::record("result", serde_json::json!({"status":e}));
                println!("error {}", e);
            }
        }
    };
    trace::scope(Some(std::path::Path::new(".")), id, 1, job).await;
}
