# Off-topic detection integration (proposed rollout notes)

- Advisory statistics only; no change to teaching replies or dimension coverage.
- Opt in with `OFF_TOPIC_DETECTION_ENABLED=1`; default disabled. Teacher-owned OpenAI keys only, no system fallback. Existing PII masking is applied on the outbound path.
- Candidate: gpt-6-luna, instructions v2, threshold 0.30. Independent synthetic holdout: 93/100 accuracy, precision 92.16%, recall 94%, F1 0.9307. Accuracy/precision/F1 did not meet provisional targets. Do not enable broadly without review.
- One record per conversation and teaching turn. Unavailable is not off-topic. Rate denominator is checked turns. Missing records are not evidence of relevance.
- Pending recovery is lazy: reading repository statistics marks pending rows older than five minutes unavailable. No automatic paid retries. This is a provisional timeout, not a durable job queue.
- Rewind integration contract: while holding the conversation lock, edit the student message and delete later messages, restore the rewind snapshot, then call `off_topic_runtime::advance_context` with the edited turn and message in the same transaction. After commit call `spawn` with its returned context. Do not spawn on rollback. The existing rewind endpoint is not implemented in the supplied baseline. Savepoint failure can leave stale statistics; the eventual rewind handler must ensure invalidation succeeds or explicitly report incomplete statistics.
- No new public statistics endpoint or UI is introduced; authorization and display requirements need maintainer approval.
- Worker test injects a synthetic probability at the provider boundary; it does not test actual teacher-key HTTP routing or a paid request.

## Validation

Run `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked --lib` and the relevant integration tests against an isolated PostgreSQL instance. Keep the feature disabled during regression tests.

## Suggested PR title

feat(chat): add opt-in per-turn off-topic statistics

## PR review notes

Teacher-owned keys, asynchronous advisory statistics, per-turn request identity, savepoint isolation and migration. Explicitly disclose provisional model quality, deferred rewind endpoint, lazy recovery, and absence of a public statistics API. No issue number is assumed.

## Off-topic guard behavior

- Disabled by default.
- Threshold: 0.50, inclusive.
- Block off-topic answers before teaching LLM calls.
- Return localized warnings.
- Rejected answers do not consume effective teaching turns.
- Exclude rejected answers and warnings from teaching history.
- Fail open on detection errors.
- Protect generation ownership.

## Validation status

- Cargo check, fmt and Clippy passed.
- Message claims: 11/11.
- Rewind regression: 16/16.
- Voice regression: 29/29.
- Dedicated concurrency, enabled voice/rewind tests, live API validation and full regression remain pending.
