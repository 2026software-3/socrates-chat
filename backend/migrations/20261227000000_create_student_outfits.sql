-- F-17.3、S-07.1：每位學生三套造型，只存各類穿戴的部件識別碼，空值是不穿戴。
-- 還沒儲存過的造型沒有資料列，由後端回預設造型，所以既有學生不需要補資料。
-- 類別與擁有狀態由後端檢查；部件被移除時該類變成空的，造型仍可使用。
CREATE TABLE student_outfits (
    user_id uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    number smallint NOT NULL CHECK (number BETWEEN 1 AND 3),
    clothes text REFERENCES store_parts (id) ON DELETE SET NULL,
    shoes text REFERENCES store_parts (id) ON DELETE SET NULL,
    accessory text REFERENCES store_parts (id) ON DELETE SET NULL,
    hat text REFERENCES store_parts (id) ON DELETE SET NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, number)
);
