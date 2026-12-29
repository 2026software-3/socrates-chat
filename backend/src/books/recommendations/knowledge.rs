//! Durable public edition evidence. Never reuse a previous student's selection.
use super::{selection::Proposal, verification::Resolution};
use crate::books::{sources::RecommendationEdition, verifications::Identity};
use sqlx::{PgPool, types::Json};

fn normalize(s: &str) -> String {
    // Keep punctuation and subtitles that distinguish different editions or authors.
    hanconv::t2s(s)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn keys(proposal: &Proposal) -> (String, String) {
    let title = proposal.title.trim();
    let title = title
        .strip_prefix('《')
        .and_then(|s| s.strip_suffix('》'))
        .unwrap_or(title);
    (normalize(title), normalize(&proposal.author))
}

// Query the indexed titles using legacy spellings. Keep the entire subtitle.
fn title_variants(title: &str) -> Vec<String> {
    // Match legacy keys in either width, without dropping the edition label.
    let mut variants = colon_variants(title);
    if title.contains(['(', '（', ')', '）']) {
        for (left, right) in [("(", ")"), ("（", "）")] {
            let variant = title.replace(['(', '（'], left).replace([')', '）'], right);
            if variant != title {
                variants.extend(colon_variants(&variant));
            }
        }
    }
    variants.sort_unstable();
    variants.dedup();
    variants
}

fn colon_variants(title: &str) -> Vec<String> {
    let Some((main, sub)) = title
        .split_once([':', '：'])
        .or_else(|| title.split_once(" — "))
        .or_else(|| title.split_once(" – "))
        .or_else(|| {
            title
                .split_once(". ")
                .filter(|(head, _)| head.chars().count() >= 2)
        })
    else {
        return vec![title.to_owned()];
    };
    let mut titles = vec![title.to_owned()];
    for separator in [". ", " — ", " – "] {
        titles.push(format!(
            "{}{}{}",
            main.trim_end(),
            separator,
            sub.trim_start()
        ));
    }
    for colon in [":", "："] {
        for left in ["", " "] {
            for right in ["", " "] {
                titles.push(format!(
                    "{}{left}{colon}{right}{}",
                    main.trim_end(),
                    sub.trim_start()
                ));
            }
        }
    }
    titles
}

fn author_key(name: &str) -> String {
    name.replace('’', "'")
        .replace('（', "(")
        .replace('）', ")")
        .replace(['・', '．', '‧', '•'], "·")
        .split('·')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("·")
}

// Only split a bilingual name present in a confirmed record. A surname, a role
// annotation, or an unverified translation supplied in the query isn't an alias.
fn author_match(stored: &str, query: &str) -> bool {
    let stored = author_key(stored);
    stored == query
        || bilingual_name(&stored).is_some_and(|(local, latin)| query == local || query == latin)
}

// Compare the entire API field to an explicitly attested Latin name.
pub(super) fn attested_latin_author(verified: &str, api: &str) -> bool {
    bilingual_name(&author_key(&normalize(verified)))
        .is_some_and(|(_, latin)| latin == normalize(api))
}

pub(super) fn local_credit(name: &str) -> Option<&str> {
    bilingual_name(name).map(|(local, _)| local)
}

fn bilingual_name(stored: &str) -> Option<(&str, &str)> {
    let (local, latin) = stored.strip_suffix([')', '）'])?.split_once(['(', '（'])?;
    bilingual_parts(local, latin)
}

fn bilingual_parts<'a>(local: &'a str, latin: &'a str) -> Option<(&'a str, &'a str)> {
    let local = local.trim();
    let latin = latin.trim();
    (local.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
        && local
            .chars()
            .all(|c| matches!(c, '\u{3400}'..='\u{9fff}' | '·' | '・' | '•' | '．' | ' '))
        && latin.split_whitespace().count() >= 2
        && latin
            .chars()
            .all(|c| (c.is_alphabetic() && c <= '\u{024f}') || matches!(c, ' ' | '.' | '-' | '\''))
        && !latin
            .split_whitespace()
            .any(|w| matches!(w, "translator" | "editor" | "translated" | "edited" | "by")))
    .then_some((local, latin))
}

// Some providers list the transliterated surname alongside a full name.
// Its presence in a contributor list does not make the surname a new alias.
fn surname_only(stored: &str, query: &str) -> bool {
    author_key(stored)
        .split(['(', '（', ';', '；', ',', '，'])
        .any(|part| {
            part.trim()
                .rsplit_once(['·', ' '])
                .is_some_and(|(_, last)| last == query)
        })
}

// Use only full names attested by this edition. Do not split a Latin name at
// a comma or take a contributor listed after a translator/editor credit.
pub(super) fn matches_credit(names: &str, author: &str) -> bool {
    edition_author(names, &author_key(&normalize(author)))
}

fn edition_author(names: &str, query: &str) -> bool {
    let names = normalize(names);
    // A verified page may join the same bilingual credits with a comma.
    // Require both complete names in order, never a subset or a role credit.
    if let Some((local, latin)) = names.split_once([';', '；'])
        && let Some((left, right)) = query.split_once([',', '，'])
        && bilingual_parts(&author_key(local), latin) == Some((left.trim(), right.trim()))
    {
        return true;
    }
    for item in names.split([';', '；', '、', '/', '／', '|', '｜']) {
        let item = item.trim();
        if [
            "译",
            "编者",
            "主编",
            "绘者",
            "translator",
            "editor",
            "translated by",
            "edited by",
        ]
        .iter()
        .any(|role| item.contains(role))
        {
            break;
        }
        let name = match item.split_once([':', '：']) {
            Some(("作者" | "著者" | "原著" | "原作者" | "author", name)) => name.trim(),
            Some(_) => break,
            None => item,
        };
        if !name.contains([',', '，'])
            && author_match(name, query)
            && (query.split_whitespace().count() >= 2
                || query
                    .chars()
                    .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
                    .count()
                    >= 3)
        {
            return true;
        }
    }
    false
}

// Keep normalized, full public credits attached to this particular edition.
// Legacy rows still support direct lookup from their saved bibliographic fields.
#[derive(serde::Serialize, serde::Deserialize)]
struct AuthorAlias {
    edition: String,
    names: [String; 2],
}

fn confirmed_aliases(
    resolution: &Resolution,
    editions: &[RecommendationEdition],
) -> Vec<AuthorAlias> {
    let mut result = Vec::new();
    for edition in editions {
        let book = &edition.book;
        let credit = author_key(&normalize(book.authors.as_deref().unwrap_or_default()));
        let verified = author_key(&normalize(&resolution.proposal.author));
        let pair = bilingual_name(&credit)
            .or_else(|| {
                credit
                    .split_once([';', '；', ',', '，'])
                    .and_then(|(a, b)| bilingual_parts(a, b))
            })
            .or_else(|| {
                // Separate sources may attest one name each. Never manufacture
                // an alias from an unverified proposal or from a surname.
                resolution.evidence.as_ref()?;
                bilingual_name(&verified)
                    .or_else(|| bilingual_parts(&verified, &credit))
                    .or_else(|| bilingual_parts(&credit, &verified))
            });
        if let Some((local, latin)) = pair
            && local
                .chars()
                .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
                .count()
                >= 3
            && !["译", "编者", "主编", "绘者"]
                .iter()
                .any(|role| local.contains(role))
            && [local, latin].iter().all(|name| {
                Proposal {
                    title: book.title.clone(),
                    author: (*name).to_owned(),
                    ..Default::default()
                }
                .query()
                .is_ok()
            })
        {
            for key in crate::books::verifications::edition_keys(std::slice::from_ref(edition)) {
                result.push(AuthorAlias {
                    edition: key,
                    names: [local.to_owned(), latin.to_owned()],
                });
            }
        }
    }
    result
}

#[derive(sqlx::FromRow)]
struct StoredIdentity {
    title_key: String,
    author_key: String,
    verified_title_key: String,
    verified_author_key: String,
    conflicted: bool,
    identities: Vec<String>,
    #[sqlx(json)]
    author_aliases: Vec<AuthorAlias>,
    #[sqlx(flatten)]
    entry: Identity,
}

pub(super) async fn find(
    pool: &PgPool,
    language: &str,
    proposal: &Proposal,
) -> Result<Option<Identity>, sqlx::Error> {
    let _lookup = super::trace::stage("knowledge_read");
    let (title, author) = keys(proposal);
    let titles = title_variants(&title);
    let author = author_key(&author);
    // A missing subtitle is a lookup hint only. Never erase two
    // different subtitles or infer an author from a surname.
    let main = title.split([':', '：']).next().unwrap_or_default().trim();
    let mut aliases = titles.clone();
    aliases.extend(titles.iter().map(hanconv::s2t));
    // Preserve the source spelling too. A traditional-to-simplified round
    // trip can change characters in an edition label.
    let spelling = proposal
        .title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    aliases.extend(title_variants(&spelling));
    let rows = sqlx::query_as::<_, StoredIdentity>(
        "SELECT title_key,author_key,verified_title_key,verified_author_key,conflicted,
                identities,name,editions,coalesce(name->'author_aliases','[]'::jsonb) AS author_aliases FROM external_book_knowledge
         WHERE language=$2 AND (title_key=ANY($1) OR verified_title_key=ANY($1) OR edition_titles && $3
            OR btrim(split_part(replace(verified_title_key,'：',':'),':',1))=$4)
         ORDER BY verified_at DESC, title_key, author_key",
    )
    .bind(&titles)
    .bind(language)
    .bind(aliases)
    .bind(main)
    .fetch_all(pool)
    .await?;
    let mut found: Option<StoredIdentity> = None;
    for mut row in rows {
        let original = titles.contains(&row.title_key);
        let verified = titles.contains(&row.verified_title_key);
        let omitted_subtitle = !verified
            && (title.contains([':', '：']) != row.verified_title_key.contains([':', '：']))
            && super::selection::title_matches(&title, &row.verified_title_key)
            && !super::selection::derivative(&title, &row.verified_title_key);
        let known_author = author_match(&row.verified_author_key, &author);
        let direct = original && author_match(&row.author_key, &author) || verified && known_author;
        if !direct
            && (surname_only(&row.author_key, &author)
                || surname_only(&row.verified_author_key, &author))
        {
            continue;
        }
        let resolution = Resolution::from_shared(&row.entry.name);
        // Restrict both the returned candidates and conflict checks to editions
        // that actually attest this spelling, even for multi-edition records.
        row.entry.editions.retain(|edition| {
            let book = &edition.book;
            let partial = omitted_subtitle
                && super::selection::title_matches(&proposal.title, &book.title)
                && !super::selection::derivative(&proposal.title, &book.title)
                && (author.split_whitespace().count() >= 2
                    || author
                        .chars()
                        .filter(|c| matches!(c, '\u{3400}'..='\u{9fff}'))
                        .count()
                        >= 3);
            let alias =
                (original || verified || partial || titles.contains(&normalize(&book.title)))
                    && (known_author
                        || row.author_aliases.iter().any(|alias| {
                            alias.names.contains(&author)
                                && crate::books::verifications::edition_keys(std::slice::from_ref(
                                    edition,
                                ))
                                .contains(&alias.edition)
                        })
                        || book
                            .authors
                            .as_deref()
                            .is_some_and(|names| edition_author(names, &author)));
            (direct || alias)
                && matches!(book.source.as_str(), "Google Books" | "Open Library")
                && !book.source_id.trim().is_empty()
                && book
                    .language
                    .as_deref()
                    .is_some_and(|l| super::selection::language_matches(l, language))
                && resolution.plausible(book, proposal)
        });
        if !direct && row.entry.editions.is_empty() {
            continue;
        }
        let matched = crate::books::verifications::edition_keys(&row.entry.editions);
        row.identities.retain(|key| matched.contains(key));
        if row.conflicted || row.identities.is_empty() || resolution.proposal.query().is_err() {
            return Ok(None);
        }
        if let Some(previous) = &mut found {
            // Multiple spellings must still identify at least one common edition.
            previous.identities.retain(|id| row.identities.contains(id));
            if previous.identities.is_empty() {
                return Ok(None);
            }
        } else {
            found = Some(row);
        }
    }
    Ok(found.map(|mut row| {
        row.entry.editions.retain(|edition| {
            let keys = crate::books::verifications::edition_keys(std::slice::from_ref(edition));
            keys.iter().any(|key| row.identities.contains(key))
        });
        row.entry
    }))
}

// Reuse the public edition under the attested original name as well as its
// translated title. Do not attach other editions from the provider's batch.
pub(super) async fn remember_translation(
    pool: &PgPool,
    language: &str,
    original: &Proposal,
    resolution: &Resolution,
    edition: &RecommendationEdition,
) -> Result<(), sqlx::Error> {
    if find(pool, language, original).await?.is_none() {
        remember(
            pool,
            language,
            original,
            resolution,
            std::slice::from_ref(edition),
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn remember(
    pool: &PgPool,
    language: &str,
    proposal: &Proposal,
    resolution: &Resolution,
    editions: &[RecommendationEdition],
) -> Result<(), sqlx::Error> {
    let (title, author) = keys(proposal);
    let (verified_title, verified_author) = keys(&resolution.proposal);
    let aliases = confirmed_aliases(resolution, editions);
    sqlx::query(
        "INSERT INTO external_book_knowledge
        (title_key,author_key,verified_title_key,verified_author_key,language,name,editions,identities)
        VALUES ($1,$2,$3,$4,$5,$6::jsonb || jsonb_build_object('author_aliases',$9::jsonb),$7,$8)
        ON CONFLICT (title_key,author_key,language) DO UPDATE SET
            conflicted = external_book_knowledge.conflicted OR NOT (external_book_knowledge.identities && EXCLUDED.identities),
            name = CASE WHEN external_book_knowledge.identities && EXCLUDED.identities THEN
                jsonb_set(external_book_knowledge.name,'{author_aliases}',
                    (SELECT COALESCE(jsonb_agg(DISTINCT a),'[]'::jsonb)
                       FROM jsonb_array_elements(COALESCE(external_book_knowledge.name->'author_aliases','[]'::jsonb)
                            || (EXCLUDED.name->'author_aliases')) AS a))
                ELSE external_book_knowledge.name END",
    )
    .bind(title)
    .bind(author)
    .bind(verified_title)
    .bind(verified_author)
    .bind(language)
    .bind(Json(resolution.shared_name()))
    .bind(Json(editions))
    .bind(crate::books::verifications::edition_keys(editions))
    .bind(Json(aliases))
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::books::sources::BookCandidate;

    #[test]
    fn edition_alias_excludes_partial_names_and_other_roles() {
        assert!(surname_only("麦可．桑德尔（michael j. sandel）", "桑德尔"));
        assert!(!surname_only(
            "麦可．桑德尔（michael j. sandel）",
            "michael j. sandel"
        ));
        for (names, bad) in [
            ("Synthetic Author", "Author"),
            (
                "Synthetic Author; 譯者：Example Translator",
                "Example Translator",
            ),
            ("Synthetic Author; 編者：Example Editor", "Example Editor"),
            ("Author; Edited by Example Editor", "Example Editor"),
            ("王小明", "王"),
            ("Synthetic Author", "Someone Else"),
        ] {
            assert!(!edition_author(names, &normalize(bad)));
        }
    }

    #[sqlx::test]
    async fn verified_full_edition_name_reuses_exact_bilingual_credits(pool: PgPool) {
        let original = Proposal {
            title: "正義：合成討論".into(),
            author: "合成作者".into(),
            ..Default::default()
        };
        let verified = Proposal {
            title: "正義: 合成討論【台灣新版】".into(),
            author: "合成作者, Synthetic Author".into(),
            ..Default::default()
        };
        let edition = RecommendationEdition {
            work_id: None,
            book: BookCandidate {
                title: verified.title.clone(),
                authors: Some("合成作者; Synthetic Author".into()),
                source: "Google Books".into(),
                source_id: "synthetic".into(),
                language: Some("zh".into()),
                isbn: None,
                description: None,
                publication_year: None,
                source_url: None,
            },
        };
        remember(
            &pool,
            "zh-TW",
            &original,
            &Resolution::original(original.clone()),
            &[edition],
        )
        .await
        .unwrap();
        for separator in [". ", " — ", " – "] {
            let variant = Proposal {
                title: original.title.replace('：', separator),
                ..original.clone()
            };
            assert!(find(&pool, "zh-TW", &variant).await.unwrap().is_some());
        }
        let different = Proposal {
            title: "正義 — 其他副標".into(),
            ..original.clone()
        };
        assert!(find(&pool, "zh-TW", &different).await.unwrap().is_none());
        let hit = find(&pool, "zh-TW", &verified).await.unwrap().unwrap();
        assert!(verified.matches(&hit.editions[0].book));
        let other = Proposal {
            author: "合成作者, Another Author".into(),
            ..verified
        };
        assert!(find(&pool, "zh-TW", &other).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn full_alias_only_returns_the_attesting_edition(pool: PgPool) {
        let proposal = Proposal {
            title: "正義".into(),
            author: "合成作者".into(),
            ..Default::default()
        };
        let edition = |id: &str, name: &str| RecommendationEdition {
            work_id: None,
            book: BookCandidate {
                source: "Google Books".into(),
                source_id: id.into(),
                title: format!("正義：版本{id}"),
                authors: Some(format!("合成作者; {name}")),
                language: Some("zh".into()),
                isbn: None,
                publication_year: None,
                description: None,
                source_url: None,
            },
        };
        remember(
            &pool,
            "zh-TW",
            &proposal,
            &Resolution::original(proposal.clone()),
            &[edition("1", "First Author"), edition("2", "Second Author")],
        )
        .await
        .unwrap();
        let mut query = Proposal {
            title: "正義: 版本1".into(),
            author: "Second Author".into(),
            ..Default::default()
        };
        assert!(find(&pool, "zh-TW", &query).await.unwrap().is_none());
        query.author = "First Author".into();
        let result = find(&pool, "zh-TW", &query).await.unwrap().unwrap();
        assert_eq!(result.editions.len(), 1);
        assert_eq!(result.editions[0].book.source_id, "1");
    }

    #[sqlx::test]
    async fn reuse_matches_title_punctuation_and_attested_author_aliases(pool: PgPool) {
        let original = Proposal {
            title: "正義：一場思辨之旅".into(),
            author: "邁可・桑德爾（Michael J. Sandel）".into(),
            ..Default::default()
        };
        let edition = RecommendationEdition {
            work_id: None,
            book: BookCandidate {
                source: "Google Books".into(),
                source_id: "edition".into(),
                title: original.title.clone(),
                authors: Some(original.author.clone()),
                language: Some("zh".into()),
                isbn: None,
                publication_year: None,
                description: None,
                source_url: None,
            },
        };
        remember(
            &pool,
            "zh-TW",
            &original,
            &Resolution::original(original.clone()),
            std::slice::from_ref(&edition),
        )
        .await
        .unwrap();
        let mut q = Proposal {
            title: "《正義: 一場思辨之旅》".into(),
            author: String::new(),
            ..Default::default()
        };
        for author in [
            "邁可．桑德爾",
            "迈可·桑德尔",
            "Michael J. Sandel",
            "邁可・桑德爾(Michael J. Sandel)",
        ] {
            q.author = author.into();
            assert!(
                find(&pool, "zh-TW", &q).await.unwrap().is_some(),
                "{author}"
            );
        }
        let mut short = q.clone();
        short.title = "正義".into();
        short.author = "Michael J. Sandel".into();
        assert!(find(&pool, "zh-TW", &short).await.unwrap().is_some());
        short.author = "Sandel".into();
        assert!(find(&pool, "zh-TW", &short).await.unwrap().is_none());
        short.author = "Michael J. Sandel".into();
        short.title = "正義：另一個副標".into();
        assert!(find(&pool, "zh-TW", &short).await.unwrap().is_none());
        for author in ["桑德爾", "Sandel", "另一位作者"] {
            q.author = author.into();
            assert!(find(&pool, "zh-TW", &q).await.unwrap().is_none());
        }
        q.author = "邁可．桑德爾".into();
        let mut other = edition;
        other.book.source_id = "different".into();
        remember(
            &pool,
            "zh-TW",
            &q,
            &Resolution::original(q.clone()),
            &[other],
        )
        .await
        .unwrap();
        assert!(find(&pool, "zh-TW", &q).await.unwrap().is_none());
        short.title = "正義".into();
        assert!(find(&pool, "zh-TW", &short).await.unwrap().is_none());
        q.title = "正義：別的作品".into();
        assert!(find(&pool, "zh-TW", &q).await.unwrap().is_none());
    }

    #[sqlx::test]
    async fn knowledge_distinguishes_author_language_and_conflicting_isbns(pool: PgPool) {
        let proposal = Proposal {
            title: "《正義》".into(),
            author: "A B".into(),
            ..Default::default()
        };
        let res = Resolution::original(proposal.clone());
        let edition = |isbn: &str| RecommendationEdition {
            work_id: None,
            book: BookCandidate {
                source: "Google Books".into(),
                source_id: "same-source".into(),
                title: "正义".into(),
                authors: Some("A B".into()),
                isbn: Some(isbn.into()),
                language: Some("zh".into()),
                publication_year: None,
                description: None,
                source_url: None,
            },
        };
        remember(&pool, "zh-TW", &proposal, &res, &[edition("9780306406157")])
            .await
            .unwrap();
        let mut alternate = proposal.clone();
        alternate.title = "正義（第二版）".into();
        let mut revised = edition("9780140449334");
        revised.book.title = alternate.title.clone();
        remember(
            &pool,
            "zh-TW",
            &alternate,
            &Resolution::original(alternate.clone()),
            &[revised],
        )
        .await
        .unwrap();
        alternate.title = "正義(第二版)".into();
        assert!(find(&pool, "zh-TW", &alternate).await.unwrap().is_some());
        alternate.title = "正義(第三版)".into();
        assert!(find(&pool, "zh-TW", &alternate).await.unwrap().is_none());
        let mut other = Proposal {
            title: "正义".into(),
            author: "a  b".into(),
            ..Default::default()
        };
        assert!(find(&pool, "zh-TW", &other).await.unwrap().is_some());
        assert!(find(&pool, "es", &other).await.unwrap().is_none());
        other.author = "Others".into();
        assert!(find(&pool, "zh-TW", &other).await.unwrap().is_none());
        remember(&pool, "zh-TW", &proposal, &res, &[edition("9780140449334")])
            .await
            .unwrap();
        assert!(find(&pool, "zh-TW", &proposal).await.unwrap().is_none());
    }
}
