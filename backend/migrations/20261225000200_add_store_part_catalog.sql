-- F-17.1、S-07.1：部件補上類別與同類固定排序，並匯入首批 12 件。
-- 同類排序 1 是免費的第一件，所有學生（含既有學生）預設擁有，不寫入點數帳本。
-- 圖檔與 3D 部件由前端以 id 對應，資料庫不存。

ALTER TABLE store_parts
    ADD COLUMN category text CHECK (category IN ('clothes', 'shoes', 'accessory', 'hat')),
    ADD COLUMN sort_order integer CHECK (sort_order >= 1);

-- 識別碼已存在時只補類別與排序，不蓋掉管理者設定的名稱、價格與狀態。
INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES
    ('robe_classic', 'clothes', 1, '古典長袍', 'Classical robe', 'Túnica clásica', 0),
    ('robe_trim', 'clothes', 2, '金邊禮袍', 'Gold-trimmed robe', 'Túnica con ribete dorado', 30),
    ('top_06', 'clothes', 3, '休閒西裝', 'Casual suit', 'Traje informal', 30),
    ('sandals', 'shoes', 1, '涼鞋', 'Sandals', 'Sandalias', 0),
    ('sneakers', 'shoes', 2, '運動鞋', 'Sneakers', 'Zapatillas deportivas', 30),
    ('boots', 'shoes', 3, '長靴', 'Tall boots', 'Botas altas', 30),
    ('round', 'accessory', 1, '復古圓框眼鏡', 'Vintage round glasses', 'Gafas redondas retro', 0),
    ('sunglasses', 'accessory', 2, '經典墨鏡', 'Classic sunglasses', 'Gafas de sol clásicas', 30),
    ('hoop', 'accessory', 3, '圓圈耳環', 'Hoop earrings', 'Pendientes de aro', 30),
    ('olive_wreath', 'hat', 1, '橄欖枝頭冠', 'Olive wreath', 'Corona de olivo', 0),
    ('mortarboard', 'hat', 2, '學士帽', 'Graduation cap', 'Birrete', 30),
    ('straw_hat', 'hat', 3, '草帽', 'Straw hat', 'Sombrero de paja', 30)
ON CONFLICT (id) DO UPDATE SET category = EXCLUDED.category, sort_order = EXCLUDED.sort_order;

-- 清單外的舊部件沒有類別可查，也沒有 3D 與縮圖：停止兌換並排到最後，買過的學生仍擁有。
UPDATE store_parts p
SET category = 'accessory', sort_order = 1000 + old.position, enabled = false
FROM (SELECT id, row_number() OVER (ORDER BY id) AS position FROM store_parts WHERE category IS NULL) old
WHERE p.id = old.id;

ALTER TABLE store_parts
    ALTER COLUMN category SET NOT NULL,
    ALTER COLUMN sort_order SET NOT NULL,
    ADD CONSTRAINT store_parts_category_sort_order_key UNIQUE (category, sort_order);
