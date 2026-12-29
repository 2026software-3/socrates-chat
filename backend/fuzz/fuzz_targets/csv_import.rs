#![no_main]

use libfuzzer_sys::fuzz_target;
use socrates_chat_backend::{
    books::import::parse_csv,
    classrooms::roster::{normalize_email, parse_student_roster},
};

fuzz_target!(|text: &str| {
    let _ = parse_student_roster(text);
    let _ = parse_csv(text);
    for word in text.split([',', '\n']) {
        if let Some(email) = normalize_email(word) {
            assert_eq!(email.matches('@').count(), 1);
            assert!(!email.contains(char::is_whitespace));
        }
    }
});
