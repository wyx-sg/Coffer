use super::*;
use crate::paths::CofferPaths;
use coffer_ipc::KbSearchRequest;

#[test]
fn indexes_searches_filters_and_rebuilds_after_delete() {
    let base = std::env::temp_dir().join(format!("coffer-kbidx-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let paths = CofferPaths::new(base.clone());
    let knowledge = paths.knowledge_dir();
    let col = knowledge.join("acct");
    let private_col = knowledge.join("private");
    fs::create_dir_all(col.join("pages/service")).unwrap();
    fs::create_dir_all(&private_col).unwrap();
    fs::write(col.join("README.md"), "# Acct\n").unwrap();
    fs::write(
        private_col.join("README.md"),
        "---\nvisibility: private\nallow_group_chat: false\n---\n",
    )
    .unwrap();
    fs::write(
            col.join("pages/service/auth.md"),
            "---\ntitle: Auth Token\nverified_at: 2026-12-01\naliases: [账号恢复, account recovery]\nsources: [wiki]\napplies_to: live\n---\n# Auth Token\nERR_AUTH_001 login fails at /api/v2/login.\nSee [[billing-refund]].\n",
        )
        .unwrap();
    fs::write(
        col.join("billing-refund.md"),
        "# Billing Refund\nRefund policy details.\n",
    )
    .unwrap();
    fs::write(
        private_col.join("secret-doc.md"),
        "# Private Secret\nprivate secretword ERR_AUTH_001\n",
    )
    .unwrap();
    let index = KbIndex::open(&paths.local_dir()).unwrap();
    let req = KbSearchRequest {
        query: "ERR_AUTH_001".to_owned(),
        collections: None,
        exclude_collections: None,
        limit: Some(5),
        include_sources: false,
        simulate_group_turn: false,
    };
    let res = index.search(&paths, &req, false).unwrap();
    assert_eq!(res.hits[0].path, "acct/pages/service/auth.md");
    assert!(res.hits[0].matched_by.contains(&"identifier".to_owned()));
    assert!(
        res.hits.iter().any(|h| h.path == "acct/billing-refund.md"
            && h.matched_by.contains(&"link_graph".to_owned()))
    );
    let group = index.search(&paths, &req, true).unwrap();
    assert!(!group.hits.iter().any(|h| h.collection == "private"));
    let filtered = index
        .search(
            &paths,
            &KbSearchRequest {
                query: "refund".to_owned(),
                collections: None,
                exclude_collections: Some(vec!["acct".to_owned()]),
                limit: None,
                include_sources: false,
                simulate_group_turn: false,
            },
            false,
        )
        .unwrap();
    assert!(filtered.hits.is_empty());
    // Modify file on disk then query without restart.
    fs::write(
        col.join("billing-refund.md"),
        "# Billing Refund\nrefund newphrasexyz details.\n",
    )
    .unwrap();
    let refreshed = index
        .search(
            &paths,
            &KbSearchRequest {
                query: "newphrasexyz".to_owned(),
                ..req.clone()
            },
            false,
        )
        .unwrap();
    assert!(
        refreshed
            .hits
            .iter()
            .any(|h| h.path == "acct/billing-refund.md")
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn sync_skips_link_rebuild_when_nothing_changed() {
    let base = std::env::temp_dir().join(format!(
        "coffer-kbidx-sync-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = fs::remove_dir_all(&base);
    let paths = CofferPaths::new(base.clone());
    let col = paths.knowledge_dir().join("acct");
    fs::create_dir_all(&col).unwrap();
    fs::write(col.join("a.md"), "# A\nSee [[b]].\n").unwrap();
    fs::write(col.join("b.md"), "# B\nTarget page.\n").unwrap();
    let index = KbIndex::open(&paths.local_dir()).unwrap();
    let knowledge = paths.knowledge_dir();
    assert_eq!(index.sync(&knowledge).unwrap(), 2);
    {
        let conn = index.lock_conn().unwrap();
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM kb_links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(links, 1);
        conn.execute("DELETE FROM kb_links", []).unwrap();
    }
    assert_eq!(index.sync(&knowledge).unwrap(), 0);
    {
        let conn = index.lock_conn().unwrap();
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM kb_links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(links, 0, "unchanged sync must skip rebuild_links");
    }
    std::thread::sleep(std::time::Duration::from_millis(10));
    fs::write(col.join("b.md"), "# B\nTarget page updated.\n").unwrap();
    assert!(index.sync(&knowledge).unwrap() > 0);
    {
        let conn = index.lock_conn().unwrap();
        let links: i64 = conn
            .query_row("SELECT COUNT(*) FROM kb_links", [], |r| r.get(0))
            .unwrap();
        assert_eq!(links, 1, "changed sync rebuilds links");
    }
    let _ = fs::remove_dir_all(&base);
}
