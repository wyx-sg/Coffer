use super::*;

fn doc(path: &str, title: &str, summary: &str, aliases: &[&str], body: &str) -> KbDocInput {
    KbDocInput {
        path: path.to_owned(),
        collection: path.split('/').next().unwrap_or("").to_owned(),
        title: title.to_owned(),
        summary: summary.to_owned(),
        aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        headings: extract_headings(body),
        body: body.to_owned(),
        verified_at: Some("2026-01-01".to_owned()),
        stale: false,
        out_links: Vec::new(),
        in_links: Vec::new(),
    }
}

#[test]
fn identifier_alias_fulltext_and_graph_signals_fuse() {
    let mut auth = doc(
        "acct/pages/known-issue/auth-token-skew.md",
        "认证 Token 时钟偏差导致 ERR_AUTH_001",
        "nodes reject ERR_AUTH_001",
        &["账号恢复", "account recovery"],
        "当节点时钟偏差超过 30s auth-svc 拒绝签发 /api/v2/account/login",
    );
    auth.out_links = vec!["acct/pages/service/auth-svc.md".to_owned()];
    let mut service = doc(
        "acct/pages/service/auth-svc.md",
        "auth-svc 服务说明",
        "auth service overview",
        &[],
        "Core authentication service.",
    );
    service.in_links = vec![auth.path.clone()];
    let other = doc(
        "growth/pages/coupon.md",
        "优惠券退款",
        "refund coupon",
        &["退款"],
        "coupon refund policy",
    );
    let docs = vec![auth, service, other];
    let by_id = search_kb(&docs, "ERR_AUTH_001", 3);
    assert_eq!(by_id[0].path, "acct/pages/known-issue/auth-token-skew.md");
    assert!(by_id[0].matched_by.contains(&"identifier".to_owned()));
    let by_path = search_kb(&docs, "/api/v2/account/login", 3);
    assert_eq!(by_path[0].path, "acct/pages/known-issue/auth-token-skew.md");
    let by_alias = search_kb(&docs, "账号恢复", 3);
    assert_eq!(
        by_alias[0].path,
        "acct/pages/known-issue/auth-token-skew.md"
    );
    assert!(by_alias[0].matched_by.contains(&"alias".to_owned()));
    let by_mixed = search_kb(&docs, "account recovery", 3);
    assert_eq!(
        by_mixed[0].path,
        "acct/pages/known-issue/auth-token-skew.md"
    );
    let graph = search_kb(&docs, "ERR_AUTH_001", 3);
    assert!(
        graph
            .iter()
            .any(|h| h.path == "acct/pages/service/auth-svc.md"
                && h.matched_by.contains(&"link_graph".to_owned()))
    );
    let zh = search_kb(&docs, "登录失败", 3);
    assert_eq!(zh[0].path, "acct/pages/known-issue/auth-token-skew.md");
}
