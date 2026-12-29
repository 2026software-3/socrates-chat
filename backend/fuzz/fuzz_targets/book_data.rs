#![no_main]

use libfuzzer_sys::fuzz_target;
use socrates_chat_backend::books::{normalize_book, normalize_isbn, store::BookData};

fuzz_target!(|text: &str| {
    if let Ok(isbn) = normalize_isbn(text) {
        assert_eq!(isbn.len(), 13);
        assert_eq!(normalize_isbn(&isbn).ok(), Some(isbn));
    }
    let Ok(book) = serde_json::from_str::<BookData>(text) else {
        return;
    };
    if let Ok(book) = normalize_book(book) {
        let once = serde_json::to_value(&book).unwrap();
        let again = normalize_book(book).expect("normalized book must stay valid");
        assert_eq!(serde_json::to_value(again).unwrap(), once);
    }
});
