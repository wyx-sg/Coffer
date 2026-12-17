//! Bilingual developer synonym expansion for tool search (zero I/O).
//! Handles bidirectional matches, CJK bigram tables and multi-word phrase intents.

use std::collections::HashMap;

use crate::bm25::{TokenizerMode, tokenize_with_mode};

const TOOL_SYNONYMS: &[(&str, &[&str])] = &[
    ("ticket", &["issue", "jira"]),
    ("bug", &["issue"]),
    ("crash", &["issue", "bug", "error"]),
    ("pr", &["pull", "request", "merge"]),
    ("mr", &["pull", "request", "merge"]),
    ("repo", &["repository", "github"]),
    ("email", &["mail", "gmail", "message"]),
    ("mail", &["email", "gmail"]),
    ("meeting", &["event", "calendar"]),
    ("schedule", &["create", "event", "calendar"]),
    ("ci", &["workflow", "job", "action"]),
    ("pipeline", &["workflow", "job"]),
    ("doc", &["document", "file", "page"]),
    ("folder", &["directory", "drive"]),
    ("db", &["database", "sql", "query"]),
    ("diff", &["review", "pull", "request"]),
    ("fold", &["merge"]),
    ("history", &["search", "list", "log"]),
    ("rollback", &["revert", "回滚"]),
    ("incident", &["故障", "alert"]),
    ("refund", &["退款"]),
    ("logistics", &["物流", "shipping"]),
    ("oncall", &["值班", "roster", "alert"]),
    ("freeze", &["冻结"]),
    ("scale", &["扩容", "replicas", "instances"]),
    ("container", &["pod", "容器"]),
    ("pod", &["container"]),
    ("wiki", &["confluence", "文档", "article"]),
    ("flag", &["开关", "feature"]),
    ("config", &["配置"]),
    ("password", &["密码", "credential"]),
    ("device", &["设备"]),
    ("address", &["地址"]),
    ("coupon", &["优惠券"]),
    ("comment", &["评论"]),
    ("archive", &["归档", "label", "labels"]),
    ("schema", &["describe", "table"]),
    ("describe", &["schema", "table"]),
    ("latency", &["p99", "metric", "prometheus"]),
    ("metric", &["latency", "prometheus"]),
    ("prometheus", &["metric", "latency"]),
    ("exception", &["error", "sentry"]),
    ("error", &["exception"]),
    ("button", &["click", "browser"]),
    ("click", &["button", "browser"]),
    ("screenshot", &["image", "picture", "capture"]),
    ("image", &["screenshot", "picture", "photo"]),
    ("picture", &["image", "photo", "screenshot"]),
    ("mock", &["fake"]),
    ("fake", &["mock"]),
    ("worklog", &["effort", "time", "hours"]),
    ("effort", &["worklog", "time", "hours"]),
    ("transition", &["close", "done", "move", "status"]),
    ("open", &["create", "new", "start"]),
    ("tell", &["send", "post", "message", "notify"]),
    ("respond", &["reply", "comment", "answer"]),
    ("discussion", &["thread", "comment", "reply"]),
    ("thumbs", &["reaction", "emoji", "like"]),
    ("announcement", &["message", "channel", "post"]),
    ("standup", &["meeting", "event", "calendar"]),
    ("reschedule", &["update", "event", "calendar", "move"]),
    ("instances", &["replicas", "scale", "deployment"]),
    ("replicas", &["scale", "instances", "deployment"]),
    ("load", &["scale", "replicas", "traffic"]),
    ("traffic", &["scale", "load", "metric"]),
    ("newsletter", &["email", "message", "mail"]),
    ("article", &["doc", "page", "confluence", "wiki"]),
    ("lookup", &["search", "get", "find"]),
    ("working", &["assignee", "status", "issue"]),
    ("story", &["issue", "ticket", "jira"]),
    ("hours", &["time", "worklog", "log"]),
    ("hour", &["time", "worklog"]),
    ("record", &["log", "add", "create", "worklog"]),
    ("grab", &["get", "take", "fetch", "copy"]),
    ("copy", &["get", "duplicate", "clone"]),
    ("design", &["figma", "ui", "frame"]),
    ("frame", &["node", "design", "figma"]),
    ("deployment", &["deploy", "release", "rollout"]),
    ("deploy", &["deployment", "release", "rollout"]),
    ("gray", &["canary", "灰度"]),
    ("environment", &["env", "环境"]),
    ("trigger", &["start", "create", "run"]),
    ("file", &["create", "issue", "report", "submit"]),
    ("tracks", &["issue", "track", "ticket"]),
    ("track", &["issue", "ticket"]),
    ("touch", &["change", "modify", "file", "edit"]),
    ("changed", &["change", "commit", "file", "list"]),
    ("who", &["assignee", "user", "actor"]),
    ("recently", &["recent", "list", "history"]),
    ("last", &["recent", "latest", "list"]),
    ("finished", &["done", "complete", "status"]),
    ("push", &["update", "move", "send", "post"]),
    ("triggered", &["trigger", "create", "run"]),
    ("pending", &["status", "list"]),
    ("show", &["list", "get", "search"]),
    ("find", &["search", "get", "list", "lookup"]),
    ("look", &["search", "get", "find", "view"]),
    ("view", &["get", "list", "show"]),
    ("see", &["get", "list", "show"]),
    ("check", &["get", "list", "status"]),
    ("download", &["get", "logs", "export"]),
    ("upload", &["send", "post", "push"]),
    ("logs", &["log", "diagnose", "failure"]),
    ("complained", &["failure", "logs", "error"]),
    ("failed", &["failure", "logs", "error"]),
    // Chinese <-> English common developer terms.
    ("工单", &["issue", "ticket", "jira"]),
    ("邮件", &["email", "gmail", "message"]),
    ("会议", &["event", "calendar"]),
    ("代码", &["code", "repository"]),
    ("手机号", &["phone"]),
    ("手机", &["phone", "mobile"]),
    ("邮箱", &["email", "mail"]),
    ("账号", &["account"]),
    ("账户", &["account"]),
    ("用户", &["user", "account"]),
    ("列表", &["list"]),
    ("查询", &["get", "list", "search", "query"]),
    ("查看", &["list", "get", "view", "show"]),
    ("查找", &["search", "find", "get"]),
    ("日程", &["calendar", "event", "schedule"]),
    ("日历", &["calendar"]),
    ("安排", &["calendar", "schedule", "event"]),
    ("合并", &["merge", "pr", "pull", "request"]),
    ("分支", &["branch"]),
    ("流转", &["transition", "move", "status"]),
    ("完成", &["done", "complete", "transition", "close"]),
    ("已完成", &["done", "transition", "close"]),
    ("发布", &["release", "deploy"]),
    ("灰度", &["gray", "canary", "release", "environment"]),
    ("环境", &["environment", "env"]),
    ("申请", &["request", "apply"]),
    ("退款", &["refund"]),
    ("订单", &["order"]),
    ("评论", &["comment"]),
    ("地址", &["address"]),
    ("设备", &["device"]),
    ("优惠券", &["coupon"]),
    ("开关", &["flag", "config"]),
    ("配置", &["config"]),
    ("密码", &["password"]),
    ("归档", &["archive", "label"]),
    ("图片", &["image", "picture"]),
    ("截图", &["screenshot", "image"]),
    ("设计", &["design", "figma"]),
    ("部署", &["deploy", "deployment", "release"]),
    ("扩容", &["scale"]),
    ("故障", &["incident", "issue"]),
    ("值班", &["oncall"]),
    ("日志", &["log"]),
    ("指标", &["metric"]),
    ("搜索", &["search", "query"]),
    ("创建", &["create", "add"]),
    ("更新", &["update", "modify"]),
    ("删除", &["delete", "remove"]),
    ("关闭", &["close", "done"]),
    ("打开", &["open", "create"]),
    ("发送", &["send", "post", "message"]),
    ("回复", &["reply", "comment"]),
    ("消息", &["message"]),
    ("频道", &["channel"]),
    ("动态", &["feed", "post"]),
];

const PHRASES: &[(&str, &[&str])] = &[
    ("thumbs up", &["reaction", "emoji", "like"]),
    ("push back", &["reschedule", "update", "event", "calendar"]),
    ("look up", &["search", "find", "get"]),
    ("on-call", &["oncall", "alert", "incident"]),
    ("on call", &["oncall", "alert", "incident"]),
    ("pull request", &["pr", "merge", "review"]),
    ("file it", &["create", "issue"]),
    ("give up", &["reaction", "like"]),
];

fn expand_text(text: &str) -> Vec<String> {
    tokenize_with_mode(text, TokenizerMode::ToolSearch)
}

fn bump(best: &mut HashMap<String, f64>, term: String, weight: f64) {
    if term.is_empty() {
        return;
    }
    best.entry(term)
        .and_modify(|w| *w = w.max(weight))
        .or_insert(weight);
}

/// Expand query tokens with bidirectional synonyms and phrase intents.
#[must_use]
pub(crate) fn expand_tool_query(query: &str) -> Vec<(String, f64)> {
    let base = expand_text(query);
    let mut best: HashMap<String, f64> = HashMap::new();
    for term in &base {
        bump(&mut best, term.clone(), 1.0);
    }

    let normalized = query.to_lowercase();
    for (phrase, alts) in PHRASES {
        if normalized.contains(phrase) {
            for alt in *alts {
                for token in expand_text(alt) {
                    bump(&mut best, token, 0.9);
                }
            }
        }
    }

    for (key, alts) in TOOL_SYNONYMS {
        let key_tokens = expand_text(key);
        let mut alt_tokens: Vec<String> = Vec::new();
        for alt in *alts {
            alt_tokens.extend(expand_text(alt));
        }
        let key_hit = key_tokens.iter().any(|tok| base.contains(tok));
        let alt_hit = alt_tokens.iter().any(|tok| base.contains(tok));
        if key_hit {
            for token in &alt_tokens {
                bump(&mut best, token.clone(), 0.7);
            }
        }
        if alt_hit {
            for token in &key_tokens {
                bump(&mut best, token.clone(), 0.7);
            }
            for token in &alt_tokens {
                bump(&mut best, token.clone(), 0.7);
            }
        }
    }

    let mut out: Vec<(String, f64)> = best.into_iter().collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}
