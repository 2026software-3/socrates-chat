-- S-07.1 3.1、#1279：聖誕節主題部件，直接上架；節慶後由管理者停用，已擁有的學生仍可使用。
-- 排序 21～29 保留給這一組主題，與其他主題錯開。
INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES
    ('santa_suit', 'clothes', 22, '聖誕裝', 'Santa suit', 'Traje de Papá Noel', 30),
    ('santa_boots', 'shoes', 22, '聖誕靴', 'Santa boots', 'Botas de Papá Noel', 30),
    ('santa_hat', 'hat', 21, '聖誕帽', 'Santa hat', 'Gorro de Papá Noel', 30);
