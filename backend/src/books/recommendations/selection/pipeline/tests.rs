use super::super::{
    matching::possible_search_title,
    prompts::{Invitation, PROMPT, Written, render_book_title, selection_prompt},
};
use super::*;
fn fixture_book(title: &str, description: Option<&str>, language: &str) -> Candidate {
    Candidate {
        web_content: Vec::new(),
        source_editions: Vec::new(),
        alternate_names: Vec::new(),
        identity_review: false,
        proposal: None,
        verification: None,
        work_id: None,
        category: RecommendationCategory::TeacherList,
        teacher_recommended: true,
        editions: vec![Edition {
            book_id: None,
            title: title.into(),
            authors: None,
            language: Some(language.into()),
            publication_year: None,
            isbn: None,
            source_url: None,
            external_sources: Vec::new(),
            description: description.map(str::to_owned),
            teacher_note: None,
        }],
    }
}

#[test]
fn default_proposals_run_separately_from_catalog_selection() {
    let mode = ProposalMode::default();
    assert_eq!(mode, ProposalMode::Parallel);
    assert!(mode.separate());
    assert!(
        mode.instruction(false)
            .contains("Select catalog books only")
    );
    let proposal = selection_prompt(Phase::Proposals, mode);
    assert!(proposal.contains("Independently propose 2–5"));
    for prompt in [proposal.as_str(), PROMPT] {
        assert!(prompt.contains("English works may appear alongside"));
        assert!(prompt.contains("put the official published translation in title"));
    }
    assert!(!proposal.contains("identity_review"));
    assert!(proposal.contains("Never copy student identity"));
    assert!(proposal.contains("cap generic topic-only matches at 59"));
    assert!(proposal.len() < PROMPT.len());
    assert_eq!("active".parse(), Ok(ProposalMode::Active));
}

#[test]
fn spanish_and_english_compete_by_relevance_without_a_quota() {
    let candidates = ["en", "es", "en"].map(|lang| fixture_book(lang, None, lang));
    let choices: Choices = serde_json::from_value(json!({"picks":[{"id":"0","score":80},{"id":"1","score":80},{"id":"2","score":90}],"proposals":[]})).unwrap();
    let books = finalize(materialize(choices, &candidates).unwrap().0, "es");
    assert_eq!(
        books
            .iter()
            .map(|b| (b.editions[0].title.as_str(), b.score))
            .collect::<Vec<_>>(),
        [("en", 90), ("es", 80), ("en", 80)]
    );
    assert!(!language_matches("es", "en"));
    assert!(!language_matches("zh-Hans", "zh-TW"));
}

#[test]
fn translation_keys_require_full_author_and_do_not_use_translator_or_substring() {
    let mut c = fixture_book("合成抉擇", None, "zh");
    c.editions[0].authors = Some("作者：大衛・合成（David Example） / 譯者：Eva Tester".into());
    let mut p = Proposal {
        title: "合成抉擇".into(),
        author: "David Example".into(),
        original_title: Some("Synthetic Choice".into()),
        original_author: Some("David Example".into()),
        ..Default::default()
    };
    let local = [c];
    assert!(catalog_has_translation(&local, "zh-TW", &p));
    for author in ["Example", "Other Example", "Eva Tester"] {
        p.author = author.into();
        assert!(!catalog_has_translation(&local, "zh-TW", &p));
    }
    p.author = "David Example".into();
    p.title = "合成抉擇導讀".into();
    assert!(!catalog_has_translation(&local, "zh-TW", &p));
}

#[test]
fn google_threshold_counts_distinct_native_works() {
    let candidates = [
        fixture_book("One", None, "en"),
        fixture_book("Dos", None, "es"),
        fixture_book("Three", None, "en"),
    ];
    let choices: Choices = serde_json::from_value(json!({"picks":[{"id":"0","score":80},{"id":"1","score":80},{"id":"2","score":90}],"proposals":[]})).unwrap();
    let mut picks: Vec<_> = materialize(choices, &candidates)
        .unwrap()
        .0
        .into_iter()
        .enumerate()
        .collect();
    assert!(!enough_google_books(&picks, "es"));
    assert!(enough_google_books(&picks, "en"));
    picks[2].1.editions[0].title = "One".into();
    assert!(!enough_google_books(&picks, "en"));
}
#[test]
fn writing_uses_only_the_verified_title() {
    assert_eq!(
        render_book_title("Lee [[TITLE]].", "El reto"),
        "Lee El reto."
    );
    let c = fixture_book("The Synthetic Choice", None, "en");
    let choices: Choices =
        serde_json::from_value(json!({"picks":[{"id":"0","score":90}],"proposals":[]})).unwrap();
    let mut books = materialize(choices, &[c]).unwrap().0;
    let req = writing_request(&json!({"language":"zh-TW"}), &writing_candidates(&books)).unwrap();
    let written = Written {
        items: vec![Invitation {
            id: "0".into(),
            reason: "《虛構譯名》延伸你的疑問。".into(),
            question: "讀完《錯誤書名》後會怎麼選？".into(),
        }],
    };
    apply_writing(&mut books, written).unwrap();
    assert_eq!(books[0].reason, "《The Synthetic Choice》延伸你的疑問。");
    assert_eq!(
        books[0].question,
        "讀完《The Synthetic Choice》後會怎麼選？"
    );
    assert!(req.system.contains("Never translate"));
}

#[test]
fn google_variants_ignore_subtitle_punctuation_but_keep_short_title() {
    let proposal = Proposal {
        title: "Vigilar y castigar: nacimiento de la prisión".into(),
        author: "Michel Foucault".into(),
        ..Default::default()
    };
    for separator in [". ", " — ", "："] {
        let corrected = Proposal {
            title: proposal.title.replace(": ", separator),
            ..proposal.clone()
        };
        let resolution = Resolution::original(corrected);
        let queries = lookup_queries(&resolution, &proposal, true).unwrap();
        assert_eq!(queries.len(), 2, "{queries:?}");
        assert_eq!(queries[1], r#""Vigilar y castigar""#);
    }
}

#[test]
fn google_titles_do_not_match_by_common_letters_alone() {
    assert!(!possible_search_title(
        "Vigilar y castigar",
        "Les surveillants de prison"
    ));
    assert!(possible_search_title(
        "La idea de la justicia",
        "Justicia, la idea de la"
    ));
}

#[test]
fn only_supplementary_open_library_searches_get_a_shorter_budget() {
    let ol = RecommendationSource::OpenLibrary;
    assert!(supplemental_deadline(ol, true, true).is_some());
    assert!(supplemental_deadline(ol, false, true).is_none());
    assert!(supplemental_deadline(ol, true, false).is_none());
    assert!(supplemental_deadline(RecommendationSource::GoogleBooks, true, true).is_none());
}

#[sqlx::test]
async fn existing_catalog_html_is_plain_in_responses_and_selection(pool: sqlx::PgPool) {
    let b:crate::books::store::Book=sqlx::query_as("INSERT INTO books(title,language,description) VALUES('Synthetic','en','<p>A &amp; B</p>') RETURNING *").fetch_one(&pool).await.unwrap();
    assert_eq!(serde_json::to_value(&b).unwrap()["description"], "A & B");
    let work = crate::books::store::get_work(&pool, b.work_id)
        .await
        .unwrap()
        .unwrap();
    let c = Candidate::from_work(work, false, "en").unwrap();
    assert_eq!(c.editions[0].description.as_deref(), Some("A & B"));
}

#[test]
fn recommendations_test_the_students_reason_and_allow_book_first_openings() {
    let proposal = include_str!("../../proposal_prompt.txt");
    let selection = include_str!("../../selection_prompt.txt");
    let writing = include_str!("../../writing_prompt.txt");
    assert!(proposal.contains("opposite judgment"));
    assert!(selection.contains("same topic"));
    assert!(writing.contains("Start with either"));
    assert!(writing.contains("begin at least one invitation"));
    assert!(!writing.contains("starting with the student"));
}

#[test]
fn google_inverted_author_keeps_the_probe_and_short_title() {
    let p = Proposal {
        title: "Synthetic Ethics: Responsibility".into(),
        author: "F. M. Example".into(),
        ..Default::default()
    };
    let corrected = Proposal {
        author: "Example, F. M.".into(),
        ..p.clone()
    };
    let r = Resolution::original(corrected.clone());
    let queries = lookup_queries(&r, &p, true).unwrap();
    assert_eq!(queries.len(), 2, "{queries:?}");
    assert_eq!(
        google_query_key(&p.query().unwrap()),
        google_query_key(&corrected.query().unwrap())
    );
    assert_ne!(
        google_query_key(&p.query().unwrap()),
        google_query_key(r#""Synthetic Ethics: Responsibility" "Example, F. N.""#)
    );
    assert_ne!(
        google_query_key(r#""One, Two" "Alice Smith""#),
        google_query_key(r#""Two One" "Alice Smith""#)
    );
    assert!(author_matches("F. M. Example", "Example, F. M."));
    assert!(!author_matches("F. M. Example", "Example, F. N."));
    assert!(!author_matches("F. M. Example", "Example"));
    assert!(!author_matches(
        "F. M. Example",
        "Translator: Example, F. M."
    ));
}
