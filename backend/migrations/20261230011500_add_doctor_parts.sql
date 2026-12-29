-- F-41.25.3.3、S-07.1 第 3.1 節：醫生主題部件，匯入時就上架，價格暫定 30 點。
-- 同類排序 21 起是醫生與聖誕節主題的號碼。

INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES
    ('doctor_coat', 'clothes', 21, '醫師袍', 'Doctor''s coat', 'Bata de médico', 30),
    ('doctor_shoes', 'shoes', 21, '黑色醫師鞋', 'Doctor''s shoes', 'Zapatos de médico', 30),
    ('face_mask', 'accessory', 21, '口罩', 'Face mask', 'Mascarilla', 30);
