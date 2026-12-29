-- 連結 Google 帳號的確認只對發起的那次登入有效；那次登入結束時，未完成的連結一併失效。
ALTER TABLE oauth_login_states
    ADD COLUMN link_session_id uuid REFERENCES sessions(id) ON DELETE CASCADE;
