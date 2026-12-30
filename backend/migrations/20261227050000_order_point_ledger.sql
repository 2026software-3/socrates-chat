-- 舊帳沒有可靠的同時刻入帳順序，保留原來的排序。只對新紀錄配號。
ALTER TABLE point_ledger ADD COLUMN posting_order bigint;
CREATE SEQUENCE point_ledger_posting_order_seq OWNED BY point_ledger.posting_order;
ALTER TABLE point_ledger ALTER COLUMN posting_order SET DEFAULT nextval('point_ledger_posting_order_seq');
