//! Durable public edition evidence. Never reuse a previous student's selection.
use super::{selection::Proposal, verification::Resolution};
use crate::books::sources::{RecommendationEdition, search_key as collapse_lower};
use crate::books::verifications::Identity;
use sqlx::{PgPool, types::Json};

#[doc(hidden)]
pub fn normalize(s: &str) -> String {
    // Keep punctuation and subtitles that distinguish different editions or authors.
    collapse_lower(&hanconv::t2s(s))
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
#[doc(hidden)]
pub fn surname_only(stored: &str, query: &str) -> bool {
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

#[doc(hidden)]
pub fn edition_author(names: &str, query: &str) -> bool {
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

#[doc(hidden)]
pub async fn find(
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
    let spelling = collapse_lower(&proposal.title);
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

#[doc(hidden)]
pub async fn remember(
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
