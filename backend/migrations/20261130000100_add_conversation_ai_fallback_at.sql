-- 備援位置只黏一段時間：記下這場對話最近一次成功用備援的時間，過了黏著期就重新從主模型開始。
-- 只往前：新增一個可為空的欄位。已經卡在備援的舊資料沒有時間戳，視為已過期，下一次呼叫就從主模型重新開始。
ALTER TABLE conversations ADD COLUMN ai_fallback_at timestamptz;
