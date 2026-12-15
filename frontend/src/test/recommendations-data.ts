export const recommendationReady = {
  status: 'ready' as const,
  recommendations: [{
    work_id: null,
    source: 'google_books' as const,
    teacher_recommended: false,
    editions: [{
      book_id: null,
      title: '合成書目：選擇與責任',
      authors: '合成作者',
      language: 'zh',
      publication_year: '2024',
      isbn: '9780306406157',
      source_url: 'https://example.test/books/synthetic',
      external_sources: [{ source: 'Google Books', source_id: 'synthetic-volume' }],
    }],
    reason: '合成推薦理由：延伸你對選擇與責任的思考。',
    question: '當結果難以預料時，你會如何判斷自己的責任？',
  }],
  teacher_reference_list: [],
  error_code: null,
  retry_at: null,
  can_retry: false,
}
