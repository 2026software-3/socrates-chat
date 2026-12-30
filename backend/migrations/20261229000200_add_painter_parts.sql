-- F-41.25.3.2、S-07.1 第 3.1 節：畫家主題的 3 件部件，匯入時就上架。
-- 同類排序排在首批之後；價格未定，先用 30 點。

INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES
    ('painter_smock', 'clothes', 12, '畫家罩衫', 'Painter''s smock', 'Blusón de pintor', 30),
    ('ear_brush', 'accessory', 11, '耳後畫筆', 'Paintbrush behind the ear', 'Pincel tras la oreja', 30),
    ('beret', 'hat', 12, '貝雷帽', 'Beret', 'Boina', 30);
