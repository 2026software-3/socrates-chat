-- F-41.25.3.1、S-07.1 第 3.1 節：農曆新年主題的 3 件部件，匯入時就上架。
-- 同類排序從 11 開始，一律排在首批之後；價格未定，先用 30 點。

INSERT INTO store_parts (id, category, sort_order, name_zh_tw, name_en, name_es, price) VALUES
    ('lunar_gown', 'clothes', 11, '長褂', 'Lunar New Year gown', 'Túnica de Año Nuevo lunar', 30),
    ('embroidered_shoes', 'shoes', 11, '繡花布鞋', 'Embroidered cloth shoes', 'Zapatos de tela bordados', 30),
    ('fortune_hat', 'hat', 11, '招財帽', 'Fortune hat', 'Gorro de la fortuna', 30);
