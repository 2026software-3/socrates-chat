//! Pure bibliographic parsing, identifier validation, and candidate matching helpers.
use serde_json::Value;

use super::BookCandidate;

pub(super) fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub(super) fn year(s: &str) -> Option<String> {
    s.split(|c: char| !c.is_ascii_digit())
        .find(|s| s.len() == 4)
        .map(str::to_owned)
}

pub(super) fn description(v: &Value) -> Option<String> {
    v.get("description")?
        .as_str()
        .or_else(|| v.pointer("/description/value")?.as_str())
        .and_then(crate::books::description::plain)
}

pub(in crate::books) fn valid_google_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

pub(super) fn google_id(item: &Value) -> Option<String> {
    let id = text(item, "id")?;
    valid_google_id(&id).then_some(id)
}

pub(super) fn google_isbns(item: &Value) -> impl Iterator<Item = String> + '_ {
    item.pointer("/volumeInfo/industryIdentifiers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("identifier")?.as_str().and_then(isbn13))
}

pub(super) fn google_candidate(item: &Value) -> Option<BookCandidate> {
    let id = google_id(item)?;
    let v = item.get("volumeInfo")?;
    let title = text(v, "title")?;
    Some(BookCandidate {
        source: "Google Books".into(),
        source_id: id.clone(),
        title,
        authors: v
            .get("authors")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .filter(|s| !s.is_empty()),
        language: text(v, "language"),
        publication_year: text(v, "publishedDate").and_then(|s| year(&s)),
        isbn: google_isbns(item).next(),
        source_url: Some(format!("https://books.google.com/books?id={id}")),
        description: description(v),
    })
}

pub(super) fn parse_ol_edition(
    data: &Value,
    id: &str,
    authors: Option<String>,
) -> Option<BookCandidate> {
    let title = text(data, "title")?;
    Some(BookCandidate {
        source: "Open Library".into(),
        source_id: id.to_owned(),
        title,
        authors,
        language: data
            .pointer("/languages/0/key")
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("/languages/"))
            .map(str::to_owned),
        publication_year: text(data, "publish_date").and_then(|s| year(&s)),
        isbn: data
            .get("isbn_13")
            .or_else(|| data.get("isbn_10"))
            .and_then(Value::as_array)
            .and_then(|a| a.iter().find_map(|v| v.as_str().and_then(isbn13))),
        source_url: Some(format!("https://openlibrary.org{id}")),
        description: description(data),
    })
}

pub(super) fn matches_query(book: &BookCandidate, query: &str) -> bool {
    if let Some(isbn) = isbn13(query) {
        return book.isbn.as_deref() == Some(&isbn);
    }
    let haystack =
        format!("{} {}", book.title, book.authors.as_deref().unwrap_or("")).to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

/// ISBN-10/13 checksum and canonical comparison; no provider guesses.
pub fn isbn13(value: &str) -> Option<String> {
    let s: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    let s = s.to_ascii_uppercase();
    if s.len() == 10 {
        let digits: Option<Vec<u32>> = s
            .chars()
            .enumerate()
            .map(|(i, c)| {
                if i == 9 && c == 'X' {
                    Some(10)
                } else {
                    c.to_digit(10)
                }
            })
            .collect();
        let digits = digits?;
        if digits
            .iter()
            .enumerate()
            .map(|(i, n)| (10 - i as u32) * n)
            .sum::<u32>()
            % 11
            != 0
        {
            return None;
        }
        let prefix = format!("978{}", &s[..9]);
        let sum: u32 = prefix
            .bytes()
            .enumerate()
            .map(|(i, b)| u32::from(b - b'0') * if i % 2 == 0 { 1 } else { 3 })
            .sum();
        return Some(format!("{prefix}{}", (10 - sum % 10) % 10));
    }
    if s.len() != 13
        || !s.bytes().all(|c| c.is_ascii_digit())
        || !(s.starts_with("978") || s.starts_with("979"))
    {
        return None;
    }
    (s.bytes()
        .enumerate()
        .map(|(i, c)| u32::from(c - b'0') * if i % 2 == 0 { 1 } else { 3 })
        .sum::<u32>()
        % 10
        == 0)
        .then_some(s)
}

pub(in crate::books) fn ol_key(value: &str, kind: &str, suffix: char) -> bool {
    value
        .strip_prefix(&format!("/{kind}/OL"))
        .and_then(|v| v.strip_suffix(suffix))
        .is_some_and(|v| !v.is_empty() && v.bytes().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod description_tests {
    use super::*;
    #[test]
    fn descriptions_are_plain_text_for_search_and_teacher_input() {
        let html = r#"<p class="lead">甲<b>乙</b>&nbsp;&amp; 丙</p><p>2 &lt; 3<br/>下一行</p><script>ignored()</script>"#;
        let expected = Some("甲乙 & 丙\n2 < 3\n下一行");
        assert_eq!(
            description(&serde_json::json!({"description":html})).as_deref(),
            expected
        );
        assert_eq!(
            description(&serde_json::json!({"description":{"value":html}})).as_deref(),
            expected
        );
        let book = crate::books::normalize_book(crate::books::store::BookData {
            title: "甲".into(),
            description: Some(html.into()),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(book.description.as_deref(), expected);
        assert_eq!(
            description(&serde_json::json!({"description":"<p>  <br></p>"})),
            None
        );
        assert_eq!(
            description(&serde_json::json!({"description":"x < y && y > z"})).as_deref(),
            Some("x < y && y > z")
        );
    }
}
