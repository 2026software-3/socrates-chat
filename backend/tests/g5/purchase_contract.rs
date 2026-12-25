use crate::common;
use common::*;
use sqlx::PgPool;

#[tokio::test]
async fn purchase_endpoints_document_auth_and_errors() {
    let app = test_app(PgPool::connect_lazy("postgres://unused@127.0.0.1:1/unused").unwrap());
    let doc = json_body(send(&app, get("/api/openapi.json", None)).await).await;
    let paths = &doc["paths"];
    assert!(paths["/api/parts"]["get"]["responses"]["200"].is_object());
    let purchase = &paths["/api/parts/{id}/purchase"]["post"];
    for status in ["400", "401", "403", "404", "409", "422", "500"] {
        assert_eq!(
            purchase["responses"][status]["content"]["application/json"]["schema"]["$ref"],
            "#/components/schemas/ErrorBody"
        );
    }
    // 過渡期：現有商店前端不送本文，所以本文選填；送了就必須帶 expected_price
    assert_ne!(purchase["requestBody"]["required"], true);
    let request = &doc["components"]["schemas"]["PurchaseRequest"];
    assert_eq!(request["required"], serde_json::json!(["expected_price"]));
    assert_eq!(request["properties"]["expected_price"]["minimum"], 0);
    assert!(paths["/api/admin/parts"]["get"]["responses"]["200"].is_object());
    let update = &paths["/api/admin/parts/{id}"]["patch"];
    assert!(update["requestBody"].is_object());
    assert_eq!(
        update["responses"]["422"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ErrorBody"
    );
    let props = &doc["components"]["schemas"]["PartView"]["properties"];
    for field in [
        "id",
        "category",
        "sort_order",
        "name_zh_tw",
        "name_en",
        "name_es",
        "price",
        "enabled",
        "owned",
    ] {
        assert!(props[field].is_object(), "PartView must document {field}");
    }
}
