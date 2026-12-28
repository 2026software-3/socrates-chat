-- 姓名上限由 30 放寬到 50 個字元（S-01.4、S-22）；只放寬，既有資料不受影響。
ALTER TABLE users
    DROP CONSTRAINT users_imported_name_check,
    ADD CONSTRAINT users_imported_name_check
        CHECK (imported_name <> '' AND char_length(imported_name) <= 50);
