//! Render external book descriptions as plain text, never as executable markup.
use html5gum::{Token, Tokenizer};
use serde::{Serialize, Serializer};

pub(super) fn serialize<S: Serializer>(
    description: &Option<String>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    description.as_deref().and_then(plain).serialize(serializer)
}

pub(super) fn plain(input: &str) -> Option<String> {
    if !input.contains('<') && !input.contains('&') {
        return (!input.trim().is_empty()).then(|| input.to_owned());
    }
    let mut out = String::new();
    let mut skip = None;
    let mut line_break = false;
    for token in Tokenizer::new(input).flatten() {
        let name = match token {
            Token::EndTag(tag) if skip.as_ref() == Some(&tag.name) => {
                skip = None;
                continue;
            }
            _ if skip.is_some() => continue,
            Token::StartTag(tag)
                if matches!(&tag.name[..], b"script" | b"style" | b"head" | b"template") =>
            {
                skip = Some(tag.name);
                continue;
            }
            Token::StartTag(tag) => tag.name,
            Token::EndTag(tag) => tag.name,
            Token::String(text) => {
                let text = String::from_utf8_lossy(&text).replace('\u{a0}', " ");
                if line_break {
                    if text.trim().is_empty() {
                        continue;
                    }
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                    out.push_str(text.trim_start());
                    line_break = false;
                } else {
                    out.push_str(&text);
                }
                continue;
            }
            _ => continue,
        };
        if matches!(
            &name[..],
            b"p" | b"br"
                | b"hr"
                | b"div"
                | b"li"
                | b"ul"
                | b"ol"
                | b"blockquote"
                | b"tr"
                | b"td"
                | b"section"
                | b"h1"
                | b"h2"
                | b"h3"
                | b"h4"
                | b"h5"
                | b"h6"
        ) {
            line_break = true;
        }
    }
    let result = out.trim();
    (!result.is_empty()).then(|| result.to_owned())
}
