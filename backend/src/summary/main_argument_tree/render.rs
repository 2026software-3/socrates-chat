use super::{DisplayNode, DisplayTree, Relation};

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render_node(node: &DisplayNode, depth: usize, out: &mut String) {
    let relationship = if depth == 0 {
        "主論點"
    } else {
        match node.node.relation {
            Some(Relation::Support) => "支持",
            Some(Relation::Attack) => "反駁",
            Some(Relation::Qualify) => "限制／條件修正",
            Some(Relation::Precision) => "精確化／補充",
            Some(Relation::Reflect) => "個人判斷／未定",
            Some(Relation::ContextOnly) => "AI 問句情境",
            None => "主論點",
        }
    };
    let mut text = String::new();
    text.push_str("<span class=tag>");
    text.push_str(&escape_html(relationship));
    text.push_str("</span><strong>");
    text.push_str(&escape_html(&node.node.label));
    text.push_str("</strong><span class=round>R");
    text.push_str(&node.node.source_round.to_string());
    text.push_str("</span>");
    let open = if depth <= 1 { " open" } else { "" };
    out.push_str("<li><details");
    out.push_str(open);
    out.push_str("><summary>");
    out.push_str(&text);
    out.push_str("</summary><p class=quote>引用：「");
    out.push_str(&escape_html(&node.node.evidence));
    out.push_str("」</p>");
    if !node.children.is_empty() {
        out.push_str("<ul>");
        for child in &node.children {
            render_node(child, depth + 1, out);
        }
        out.push_str("</ul>");
    }
    out.push_str("</details></li>");
}

pub fn render_html(tree: &DisplayTree) -> String {
    let mut html = String::from(
        r#"<!doctype html><html lang="zh-Hant"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>主論點樹</title><style>
:root{color-scheme:light}body{font:15px/1.65 system-ui,"Noto Sans TC",sans-serif;background:#f5f7fc;color:#1d2a3d;max-width:960px;margin:24px auto;padding:0 16px}h1{font-size:20px}p.intro{color:#65758e}ul{list-style:none;padding-left:18px;border-left:2px solid #dbe3f0}li{margin:9px 0}details{border:1px solid #dbe3f0;border-left:4px solid #4168c0;border-radius:9px;background:white;overflow:hidden}summary{cursor:pointer;padding:9px 11px;list-style:none}summary::-webkit-details-marker{display:none}summary:hover{background:#edf3ff}strong{font-weight:680}.tag{display:inline-block;background:#e8eef9;color:#375584;font-size:12px;border-radius:5px;padding:2px 6px;margin-right:8px}.round{float:right;color:#65758e;font-size:12px}.quote{font-size:13px;color:#52627b;margin:0;padding:0 12px 10px}details>ul{margin:0 12px 12px 16px}body>ul{padding-left:0;border:0}.canvas{overflow-x:auto}.views{display:flex;align-items:center;gap:20px;width:max-content;min-width:100%}.view{width:360px;flex:none}.change{width:240px;flex:none}li li details{border-left-color:#29916b}li li li details{border-left-color:#b57d36}@media(max-width:600px){body{margin:12px auto;padding:0 10px}ul{padding-left:10px}.round{float:none;display:inline-block;margin-left:6px}}
</style></head><body><h1>"#,
    );
    html.push_str(&escape_html(&tree.title));
    html.push_str("</h1><p class=intro>點擊展開論點與來源引文；結果尚未人工複核。</p>");
    if let (Some(original), Some(transition)) = (&tree.original_root, tree.transitions.first()) {
        html.push_str(
            "<div class=canvas><div class=views><section class=view><h2>原先立場</h2><ul>",
        );
        render_node(original, 0, &mut html);
        html.push_str("</ul></section><div class=change><details open><summary>→ ");
        html.push_str(&escape_html(&transition.label));
        html.push_str("</summary><p class=quote>引用：「");
        html.push_str(&escape_html(&transition.evidence));
        html.push_str("」</p></details></div><section class=view><h2>目前立場</h2><ul>");
        render_node(&tree.root, 0, &mut html);
        html.push_str("</ul></section></div></div>");
    } else {
        html.push_str("<ul>");
        render_node(&tree.root, 0, &mut html);
        html.push_str("</ul>");
    }
    html.push_str("</body></html>");
    html
}
